#!/usr/bin/env python3
"""Stands in for AWS, to run the real serverless programs on one machine with no AWS involved.

Plays API Gateway (with its event format and size limits), the Lambda runtime API (with several
instances of the function, as Lambda runs), Parameter Store, and Step Functions (which runs
srv-convert, then tells the results function). With --server, the host runs as it does in a container
instead of API Gateway and Lambda, with several copies of it and credentials from its "task". The database and object storage are real ones you
point it at, and everything else is the same programs that run on AWS.

What this can't tell you is whether anything works on AWS itself: IAM, CloudFront, Fargate and Aurora
DSQL are all left out. See packages/cdk/README.md.
"""
import argparse, base64, http.client, http.server, itertools, json, os, queue, subprocess, sys, threading, time, uuid

MAX_GATEWAY_BYTES = 10 * 1024 * 1024  # API Gateway's limit on a request
MAX_LAMBDA_BYTES = 6 * 1024 * 1024  # Lambda's limit on an invocation or its response
GATEWAY_TIMEOUT = 30  # API Gateway's limit on how long a function can take


class Function:
    """A Lambda function: invocations wait here for one of its instances to ask for them."""

    def __init__(self):
        self.waiting = queue.Queue()
        self.answers = {}

    def invoke(self, event, timeout):
        request_id = str(uuid.uuid4())
        answered = queue.Queue()
        self.answers[request_id] = answered
        self.waiting.put((request_id, event))
        try:
            return answered.get(timeout=timeout)
        finally:
            self.answers.pop(request_id, None)

    def server(self, port):
        function = self

        class Runtime(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def do_GET(self):
                request_id, event = function.waiting.get()
                body = json.dumps(event).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Lambda-Runtime-Aws-Request-Id", request_id)
                self.send_header("Lambda-Runtime-Deadline-Ms", str(int(time.time() * 1000) + 900_000))
                self.send_header("Lambda-Runtime-Invoked-Function-Arn", "arn:aws:lambda:us-east-1:000000000000:function:local")
                self.end_headers()
                self.wfile.write(body)

            def do_POST(self):
                length = self.headers.get("Content-Length")
                if length is not None:
                    body = self.rfile.read(int(length))
                else:  # chunked, for a response being streamed
                    body = b""
                    while True:
                        size = int(self.rfile.readline().strip() or b"0", 16)
                        if size == 0:
                            self.rfile.readline()
                            break
                        body += self.rfile.read(size)
                        self.rfile.readline()
                parts = self.path.split("/")
                if "init" in parts:
                    print(f"function failed to start: {body[:500]!r}", file=sys.stderr, flush=True)
                elif len(parts) > 4 and parts[4] in function.answers:
                    function.answers[parts[4]].put((parts[5], body))
                self.send_response(202)
                self.send_header("Content-Length", "0")
                self.end_headers()

        threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", port), Runtime).serve_forever, daemon=True).start()


def gateway(port, function, origin_secret):
    class Gateway(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def answer(self, status, body=b"", headers=()):
            self.send_response(status)
            for name, value in headers:
                self.send_header(name, value)
            if not any(name.lower() == "content-length" for name, _ in headers) and self.command != "HEAD":
                self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)

        def refuse(self, status, message):
            self.answer(status, json.dumps({"message": message}).encode(), [("Content-Type", "application/json")])

        def handle_any(self):
            length = int(self.headers.get("Content-Length") or 0)
            if length > MAX_GATEWAY_BYTES:
                self.close_connection = True
                return self.refuse(413, "Request Entity Too Large")
            body = self.rfile.read(length) if length else b""

            path, _, query = self.path.partition("?")
            headers = {}
            for name, value in self.headers.items():
                headers[name.lower()] = f"{headers[name.lower()]},{value}" if name.lower() in headers else value
            # What CloudFront adds, which this is also standing in for.
            if origin_secret:
                headers["x-srv-origin"] = origin_secret
            event = {
                "version": "2.0",
                "routeKey": "$default",
                "rawPath": path,
                "rawQueryString": query,
                "headers": headers,
                "requestContext": {
                    "accountId": "000000000000", "apiId": "local", "domainName": "local", "domainPrefix": "local",
                    "http": {"method": self.command, "path": path, "protocol": "HTTP/1.1", "sourceIp": "127.0.0.1", "userAgent": headers.get("user-agent", "")},
                    "requestId": str(uuid.uuid4()), "routeKey": "$default", "stage": "$default", "time": "", "timeEpoch": int(time.time() * 1000),
                },
                "isBase64Encoded": True,
                "body": base64.b64encode(body).decode(),
            }
            if len(json.dumps(event)) > MAX_LAMBDA_BYTES:
                self.close_connection = True
                return self.refuse(413, "Request Entity Too Large")
            try:
                kind, answer = function.invoke(event, GATEWAY_TIMEOUT)
            except queue.Empty:
                return self.refuse(503, "Service Unavailable")
            if kind != "response" or len(answer) > MAX_LAMBDA_BYTES:
                return self.refuse(500, "Internal Server Error")

            answer = json.loads(answer)
            data = answer.get("body") or ""
            data = base64.b64decode(data) if answer.get("isBase64Encoded") else data.encode()
            pairs = [(k, v) for k, v in (answer.get("headers") or {}).items() if k.lower() != "content-length"]
            pairs += [(k, v) for k, values in (answer.get("multiValueHeaders") or {}).items() for v in values if k.lower() != "content-length"]
            self.answer(answer.get("statusCode", 200), data, pairs)

        do_GET = do_POST = do_PUT = do_DELETE = do_HEAD = do_OPTIONS = handle_any

    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Gateway)
    threading.Thread(target=server.serve_forever, daemon=True).start()


def load_balancer(port, targets, origin_secret):
    """CloudFront and a load balancer: adds the secret header, and takes turns between servers."""
    turns = itertools.cycle(targets)

    class Balancer(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def handle_any(self):
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length) if length else None
            server = http.client.HTTPConnection("127.0.0.1", next(turns), timeout=60)
            try:
                headers = {k: v for k, v in self.headers.items() if k.lower() not in ("connection", "x-srv-origin")}
                server.request(self.command, self.path, body, dict(headers, **{"x-srv-origin": origin_secret}))
                answer = server.getresponse()
                data = answer.read()
                self.send_response(answer.status)
                for name, value in answer.getheaders():
                    if name.lower() not in ("connection", "transfer-encoding", "content-length", "date"):
                        self.send_header(name, value)
                size = answer.getheader("Content-Length") if self.command == "HEAD" else str(len(data))
                if size is not None:
                    self.send_header("Content-Length", size)
                self.end_headers()
                self.wfile.write(data)
            finally:
                server.close()

        do_GET = do_POST = do_PUT = do_DELETE = do_HEAD = do_OPTIONS = handle_any

    threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", port), Balancer).serve_forever, daemon=True).start()


def aws_services(port, parameters, args, env, results):
    """Parameter Store, a state machine that does what @srv-video/cdk's does, and credentials for containers."""

    def convert(video):
        task = dict(env, SRV_VIDEO_ID=video["id"], SRV_INPUT_KEY=video["input_key"])
        finished = subprocess.run([args.convert], env=task, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print(f"conversion of {video['id']} exited {finished.returncode}", flush=True)
        event = dict(video, crashed=finished.returncode != 0)
        kind, answer = results.invoke(event, 300)
        if kind != "response":
            print(f"results function failed: {answer[:400]!r}", file=sys.stderr, flush=True)

    class Services(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def do_GET(self):
            reply = {"AccessKeyId": args.s3_key, "SecretAccessKey": args.s3_secret, "Token": "", "Expiration": "2099-01-01T00:00:00Z"}
            body = json.dumps(reply).encode()
            self.send_response(200 if self.path == "/credentials" else 404)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            target = self.headers.get("X-Amz-Target", "")
            request = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
            if target == "AmazonSSM.GetParameter":
                reply = {"Parameter": {"Name": request["Name"], "Type": "SecureString", "Value": parameters[request["Name"]], "Version": 1}}
            elif target == "AWSStepFunctions.StartExecution":
                threading.Thread(target=convert, args=(json.loads(request["input"]),), daemon=True).start()
                reply = {"executionArn": f"arn:aws:states:us-east-1:000000000000:execution:local:{request['name']}", "startDate": time.time()}
            else:
                print(f"unexpected AWS call: {target}", file=sys.stderr, flush=True)
                self.send_response(400)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            body = json.dumps(reply).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/x-amz-json-1.1")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", port), Services).serve_forever, daemon=True).start()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--aws-bin", default="target/debug/srv-aws")
    parser.add_argument("--server", action="store_true", help="run the host as a server in containers, rather than in Lambda")
    parser.add_argument("--convert", default="target/debug/srv-convert")
    parser.add_argument("--port", type=int, default=18600, help="where to listen, as API Gateway; the next three are used too")
    parser.add_argument("--instances", type=int, default=4, help="how many instances of the API function to run, or of the server")
    parser.add_argument("--admin", required=True, help="the fingerprint of an admin")
    parser.add_argument("--database-url", required=True)
    parser.add_argument("--s3-endpoint", required=True)
    parser.add_argument("--s3-key", required=True)
    parser.add_argument("--s3-secret", required=True)
    parser.add_argument("--bucket", default="srv")
    args = parser.parse_args()

    origin_secret = uuid.uuid4().hex
    parameters = {"/srv/public-url": f"http://127.0.0.1:{args.port}", "/srv/secret": uuid.uuid4().hex, "/srv/origin-secret": origin_secret, "/srv/database-url": args.database_url}
    api, results = Function(), Function()
    results.server(args.port + 2)
    servers = [args.port + 10 + n for n in range(args.instances)]
    if args.server:
        load_balancer(args.port, servers, origin_secret)
    else:
        api.server(args.port + 1)
        gateway(args.port, api, origin_secret)

    env = {
        "PATH": os.environ.get("PATH", ""),
        "AWS_REGION": "us-east-1",
        "AWS_ACCESS_KEY_ID": args.s3_key,
        "AWS_SECRET_ACCESS_KEY": args.s3_secret,
        "AWS_LAMBDA_FUNCTION_NAME": "local",
        "AWS_LAMBDA_FUNCTION_MEMORY_SIZE": "512",
        "AWS_LAMBDA_FUNCTION_VERSION": "1",
        # Everything AWS goes here, whatever credentials this machine has.
        "AWS_ENDPOINT_URL_SSM": f"http://127.0.0.1:{args.port + 3}",
        "AWS_ENDPOINT_URL_SFN": f"http://127.0.0.1:{args.port + 3}",
        "AWS_CONFIG_FILE": "/dev/null",
        "AWS_SHARED_CREDENTIALS_FILE": "/dev/null",
        "AWS_EC2_METADATA_DISABLED": "true",
        "TMPDIR": os.environ.get("TMPDIR", "/tmp"),
        "SRV_BUCKET": args.bucket,
        "SRV_S3_ENDPOINT": args.s3_endpoint,
        "SRV_DATABASE_URL_PARAM": "/srv/database-url",
        "SRV_ADMINS": json.dumps([args.admin]),
        "SRV_STATE_MACHINE_ARN": "arn:aws:states:us-east-1:000000000000:stateMachine:local",
        "SRV_PUBLIC_URL_PARAM": "/srv/public-url",
        "SRV_SECRET_PARAM": "/srv/secret",
        "SRV_ORIGIN_SECRET_PARAM": "/srv/origin-secret",
    }
    # A container has a role, with no keys in its environment.
    container = {k: v for k, v in env.items() if k not in ("AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY") and not k.startswith("AWS_LAMBDA")}
    container["AWS_CONTAINER_CREDENTIALS_FULL_URI"] = f"http://127.0.0.1:{args.port + 3}/credentials"
    aws_services(args.port + 3, parameters, args, container, results)

    if args.server:
        instances = [subprocess.Popen([args.aws_bin], env=dict(container, SRV_AWS_ROLE="server", SRV_BIND="127.0.0.1", SRV_PORT=str(port))) for port in servers]
    else:
        instances = [subprocess.Popen([args.aws_bin], env=dict(env, SRV_AWS_ROLE="api", AWS_LAMBDA_RUNTIME_API=f"127.0.0.1:{args.port + 1}")) for _ in range(args.instances)]
    instances.append(subprocess.Popen([args.aws_bin], env=dict(env, SRV_AWS_ROLE="results", AWS_LAMBDA_RUNTIME_API=f"127.0.0.1:{args.port + 2}")))
    print(f"ready at http://127.0.0.1:{args.port}", flush=True)
    try:
        while all(instance.poll() is None for instance in instances):
            time.sleep(0.5)
        print("a function exited", file=sys.stderr, flush=True)
    finally:
        for instance in instances:
            instance.kill()
    sys.exit(1)


if __name__ == "__main__":
    main()
