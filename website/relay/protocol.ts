// What clients and the transfer server say to each other. It's written up for other people in
// app/transfer/protocol.md, so change both.

/** How long a session lasts, whatever happens in it. */
export const SESSION_SECONDS = 10 * 60;
/** The most `data` in one message, in characters. API Gateway takes 32 KB in all. */
export const MAX_DATA = 24 * 1024;
/** The most `data` in a whole session, in characters, both ways. */
export const MAX_TOTAL = 2 * 1024 * 1024;

export type FromClient =
  | { action: 'create' }
  | { action: 'join'; session: string }
  | { action: 'send'; data: string };

export type ErrorCode =
  /** Not something the server understands. */
  | 'bad-message'
  /** `data` is over `MAX_DATA`. */
  | 'too-large'
  /** This connection is already in a session, and can only ever be in one. */
  | 'in-session'
  /** There's no such session, or it's over, or it already has both its devices. */
  | 'not-found'
  /** Nobody has joined yet, so there's nobody to send to. */
  | 'not-joined'
  /** The session has passed on as much as it can. */
  | 'limit'
  | 'internal';

export type FromServer =
  | { type: 'created'; session: string; expires_at: number }
  | { type: 'joined' }
  /** The last `send` was passed on, so the next one can go. */
  | { type: 'sent' }
  | { type: 'data'; data: string }
  | { type: 'left' }
  | { type: 'error'; code: ErrorCode; message: string };

const SESSION = /^[A-Za-z0-9_-]{22}$/;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

/** What a client said, or why it isn't something a client can say. */
export function parse(text: string): FromClient | { error: ErrorCode; message: string } {
  const bad = (message: string) => ({ error: 'bad-message' as const, message });
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return bad('Messages have to be JSON');
  }
  if (typeof value !== 'object' || value === null) return bad('Messages have to be JSON objects');
  const { action, session, data } = value as Record<string, unknown>;
  switch (action) {
    case 'create':
      return { action };
    case 'join':
      return typeof session === 'string' && SESSION.test(session) ? { action, session } : bad("That isn't a session id");
    case 'send':
      if (typeof data !== 'string' || data === '') return bad('There is no data to send');
      if (data.length > MAX_DATA) return { error: 'too-large', message: `Send at most ${MAX_DATA} characters at once` };
      return BASE64.test(data) ? { action, data } : bad('data has to be base64');
    default:
      return bad('action has to be create, join or send');
  }
}
