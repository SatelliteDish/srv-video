#!/usr/bin/env python3
"""Stands in for AWS, to run the real serverless programs on one machine with no AWS involved.

Plays API Gateway (with its event format and size limits), the Lambda runtime API (with several
instances of the function, as Lambda runs), Parameter Store, and Step Functions (which runs
srv-convert, then tells the results function). The database and object storage are real ones you
point it at, and everything else is the same programs that run on AWS.

What this can't tell you is whether anything works on AWS itself: IAM, CloudFront, Fargate and Aurora
DSQL are all left out. See deploy/aws/README.md.
"""
import argparse, base64, http.client, http.server, json, os, queue, subprocess, sys, threading, time, uuid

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

        do_GET = do_POST = do_PUT = do_DELETE = do_HEAD = handle_any

    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Gateway)
    threading.Thread(target=server.serve_forever, daemon=True).start()


def aws_services(port, parameters, args, env, results):
    """Parameter Store, and a state machine that does what deploy/aws/template.yaml's does."""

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
    parser.add_argument("--lambda-bin", default="target/debug/srv-lambda")
    parser.add_argument("--convert", default="target/debug/srv-convert")
    parser.add_argument("--port", type=int, default=18600, help="where to listen, as API Gateway; the next three are used too")
    parser.add_argument("--instances", type=int, default=4, help="how many instances of the API function to run")
    parser.add_argument("--admin", required=True, help="the fingerprint of an admin")
    parser.add_argument("--database-url", required=True)
    parser.add_argument("--s3-endpoint", required=True)
    parser.add_argument("--s3-key", required=True)
    parser.add_argument("--s3-secret", required=True)
    parser.add_argument("--bucket", default="srv")
    args = parser.parse_args()

    origin_secret = uuid.uuid4().hex
    parameters = {"/srv/public-url": f"http://127.0.0.1:{args.port}", "/srv/secret": uuid.uuid4().hex, "/srv/origin-secret": origin_secret}
    api, results = Function(), Function()
    api.server(args.port + 1)
    results.server(args.port + 2)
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
        "SRV_DATABASE_URL": args.database_url,
        "SRV_ADMINS": json.dumps([args.admin]),
        "SRV_STATE_MACHINE_ARN": "arn:aws:states:us-east-1:000000000000:stateMachine:local",
        "SRV_PUBLIC_URL_PARAM": "/srv/public-url",
        "SRV_SECRET_PARAM": "/srv/secret",
        "SRV_ORIGIN_SECRET_PARAM": "/srv/origin-secret",
    }
    aws_services(args.port + 3, parameters, args, env, results)

    instances = [subprocess.Popen([args.lambda_bin], env=dict(env, SRV_LAMBDA_ROLE="api", AWS_LAMBDA_RUNTIME_API=f"127.0.0.1:{args.port + 1}")) for _ in range(args.instances)]
    instances.append(subprocess.Popen([args.lambda_bin], env=dict(env, SRV_LAMBDA_ROLE="results", AWS_LAMBDA_RUNTIME_API=f"127.0.0.1:{args.port + 2}")))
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
