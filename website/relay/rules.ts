// What the transfer server does, without saying where it runs. It pairs two connections and passes
// messages between them. It can't read those, as only the two devices have the key: see client.ts.
import { randomBytes } from 'node:crypto';

import { MAX_TOTAL, SESSION_SECONDS, parse, type ErrorCode, type FromServer } from './protocol.ts';

/** Where sessions are kept. Each of these happens all at once or not at all, as connections race. */
export interface Store {
  /** Starts a session. False if the connection is already in one. */
  create(session: string, sender: string, expiresAt: number): Promise<boolean>;
  /** Takes a session's one free place, giving who started it. */
  join(session: string, receiver: string, now: number): Promise<{ sender: string } | 'not-found' | 'in-session'>;
  /** Counts `size` towards what a connection's session has passed on, giving who to pass it to. */
  count(connection: string, size: number, limit: number, now: number): Promise<{ peer: string } | 'not-found' | 'not-joined' | 'limit'>;
  /** Forgets a connection's session, giving whoever else was in it. */
  end(connection: string): Promise<{ peer: string | null }>;
}

/** Sends to a connection. False if it isn't there any more. */
export type Send = (connection: string, message: FromServer) => Promise<boolean>;

export interface Relay {
  message(connection: string, text: string): Promise<void>;
  disconnect(connection: string): Promise<void>;
}

const MESSAGES: Record<Exclude<ErrorCode, 'bad-message' | 'too-large' | 'internal'>, string> = {
  'in-session': 'This connection is already in a session',
  // The same whatever the reason, so that guessing gets nowhere.
  'not-found': "That session isn't available. It may have ended, or already be in use",
  'not-joined': 'Nobody has joined yet',
  limit: 'This session has passed on as much as it can',
};

export function createRelay(store: Store, send: Send, clock: () => number = () => Math.floor(Date.now() / 1000)): Relay {
  const refuse = (connection: string, code: keyof typeof MESSAGES) => send(connection, { type: 'error', code, message: MESSAGES[code] });

  const disconnect = async (connection: string) => {
    const { peer } = await store.end(connection);
    if (peer) await send(peer, { type: 'left' });
  };

  const message = async (connection: string, text: string) => {
    const said = parse(text);
    if ('error' in said) {
      await send(connection, { type: 'error', code: said.error, message: said.message });
      return;
    }
    switch (said.action) {
      case 'create': {
        const session = randomBytes(16).toString('base64url');
        const expiresAt = clock() + SESSION_SECONDS;
        if (await store.create(session, connection, expiresAt)) await send(connection, { type: 'created', session, expires_at: expiresAt });
        else await refuse(connection, 'in-session');
        return;
      }
      case 'join': {
        const joined = await store.join(said.session, connection, clock());
        if (typeof joined === 'string') {
          await refuse(connection, joined);
          return;
        }
        // The sender first, so that it knows before anything the other says can reach it.
        if (await send(joined.sender, { type: 'joined' })) await send(connection, { type: 'joined' });
        else await leave(connection, joined.sender);
        return;
      }
      case 'send': {
        const counted = await store.count(connection, said.data.length, MAX_TOTAL, clock());
        if (typeof counted === 'string') {
          await refuse(connection, counted);
          return;
        }
        if (await send(counted.peer, { type: 'data', data: said.data })) await send(connection, { type: 'sent' });
        else await leave(connection, counted.peer);
      }
    }
  };

  /** Ends a session whose `gone` side went without saying so. */
  const leave = async (connection: string, gone: string) => {
    await store.end(gone);
    await send(connection, { type: 'left' });
  };

  return { message, disconnect };
}
