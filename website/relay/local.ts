// The transfer server on this computer, for working on something that uses it: pnpm relay
import { randomUUID } from 'node:crypto';
import type { AddressInfo } from 'node:net';
import { fileURLToPath } from 'node:url';

import { WebSocketServer, type WebSocket } from 'ws';

import { memoryStore } from './memory.ts';
import { createRelay, type Store } from './rules.ts';

/** API Gateway closes the connection on anything larger. */
const MAX_FRAME = 32 * 1024;

export interface LocalRelay { url: string; close(): Promise<void> }

/** For tests, `seen` is given everything that goes through, and `slowSent` is how long to hold back each `sent`. */
export async function startRelay({ port = 0, host = '127.0.0.1', store = memoryStore(), clock, seen, slowSent = 0 }: {
  port?: number; host?: string; store?: Store; clock?: () => number; seen?: (text: string) => void; slowSent?: number;
} = {}): Promise<LocalRelay> {
  const sockets = new Map<string, WebSocket>();
  const relay = createRelay(store, async (connection, message) => {
    const socket = sockets.get(connection);
    if (socket?.readyState !== 1) return false;
    if (message.type === 'sent' && slowSent) await new Promise((resolve) => setTimeout(resolve, slowSent));
    const text = JSON.stringify(message);
    seen?.(text);
    socket.send(text);
    return true;
  }, clock);

  const server = new WebSocketServer({ port, host, maxPayload: MAX_FRAME });
  server.on('connection', (socket) => {
    const id = randomUUID();
    sockets.set(id, socket);
    socket.on('message', (data, binary) => {
      const text = binary ? '' : data.toString();
      seen?.(text);
      relay.message(id, text).catch((e: unknown) => console.error(e));
    });
    socket.on('error', () => {});
    socket.on('close', () => {
      sockets.delete(id);
      relay.disconnect(id).catch((e: unknown) => console.error(e));
    });
  });
  await new Promise<void>((resolve, reject) => { server.once('listening', resolve); server.once('error', reject); });
  return {
    url: `ws://${host}:${(server.address() as AddressInfo).port}`,
    close: () => new Promise((resolve) => {
      for (const socket of server.clients) socket.terminate();
      server.close(() => resolve());
    }),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { url } = await startRelay({ port: Number(process.env.PORT ?? 3002), host: process.env.HOST });
  console.log(`The transfer server is at ${url}`);
}
