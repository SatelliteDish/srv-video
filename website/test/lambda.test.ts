// The transfer server as it is on AWS, with API Gateway played by a WebSocket server: it calls the handler
// for each message, and takes what the handler sends back over HTTP. Needs DYNAMODB, see store.test.ts.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { test } from 'node:test';

import { CreateTableCommand, DynamoDBClient, ScanCommand } from '@aws-sdk/client-dynamodb';
import type { APIGatewayProxyWebsocketEventV2 } from 'aws-lambda';
import { WebSocketServer, type WebSocket } from 'ws';

import { offer, receive } from '../relay/client.ts';

const endpoint = process.env.DYNAMODB;

test('whole transfers go through the Lambda function', { skip: endpoint ? false : 'needs DYNAMODB' }, async (t) => {
  const sockets = new Map<string, WebSocket>();
  const server = createServer((req, res) => {
    const socket = sockets.get(decodeURIComponent(/\/@connections\/([^/?]+)/.exec(req.url ?? '')?.[1] ?? ''));
    const body: Buffer[] = [];
    req.on('data', (chunk: Buffer) => body.push(chunk)).on('end', () => {
      if (socket?.readyState !== 1) { res.writeHead(410, { 'x-amzn-errortype': 'GoneException' }).end('{}'); return; }
      socket.send(Buffer.concat(body).toString());
      res.writeHead(200).end();
    });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address() as AddressInfo;

  const TABLE = `lambda-${randomUUID()}`;
  Object.assign(process.env, { TABLE, API_ENDPOINT: `http://127.0.0.1:${port}/v1`, AWS_ENDPOINT_URL_DYNAMODB: endpoint, AWS_REGION: 'us-east-1', AWS_ACCESS_KEY_ID: 'x', AWS_SECRET_ACCESS_KEY: 'x' });
  const db = new DynamoDBClient({});
  await db.send(new CreateTableCommand({ TableName: TABLE, BillingMode: 'PAY_PER_REQUEST', KeySchema: [{ AttributeName: 'pk', KeyType: 'HASH' }], AttributeDefinitions: [{ AttributeName: 'pk', AttributeType: 'S' }] }));
  const { handler } = await import('../relay/lambda.ts');

  const running = new Set<Promise<unknown>>();
  const call = (connectionId: string, eventType: string, body?: string) => {
    const result = handler({ requestContext: { connectionId, eventType }, body, isBase64Encoded: false } as unknown as APIGatewayProxyWebsocketEventV2);
    running.add(result);
    void result.finally(() => running.delete(result));
  };
  const gateway = new WebSocketServer({ server, maxPayload: 32 * 1024 });
  gateway.on('connection', (socket) => {
    const id = randomUUID();
    sockets.set(id, socket);
    socket.on('message', (data) => call(id, 'MESSAGE', String(data)));
    socket.on('close', () => { sockets.delete(id); call(id, 'DISCONNECT'); });
  });
  t.after(() => { gateway.close(); server.close(); server.closeAllConnections(); });

  const url = `ws://127.0.0.1:${port}`;
  await Promise.all([0, 10, 200_000].map(async (size) => {
    const contents = crypto.getRandomValues(new Uint8Array(Math.min(size, 65_536)));
    const offered = await offer(url);
    const received = receive(url, offered.code, 'Phone');
    assert.equal(await offered.joined(), 'Phone');
    await offered.send(contents);
    assert.deepEqual(Buffer.from(await received), Buffer.from(contents));
    await assert.rejects(receive(url, offered.code, 'Too late'), /isn't available/);
  }));

  while (sockets.size || running.size) await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal((await db.send(new ScanCommand({ TableName: TABLE, ConsistentRead: true }))).Count, 0, 'nothing is kept');
});
