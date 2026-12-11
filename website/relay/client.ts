// A reference client for the transfer server, for other implementations to be ported from. It only
// uses what browsers and Node both have: WebSocket and WebCrypto.
//
// The two devices share a code, such as by one showing it and the other scanning it. The code has a key
// in it that never goes to the server, so the server can't read or change what it passes on.
import { SESSION_SECONDS, type FromClient, type FromServer } from './protocol.ts';

/** The most that fits in a transfer, once encrypted and encoded. */
export const MAX_CONTENTS = 1024 * 1024;
const CHUNK = 16 * 1024;
const VERSION = '1';

/** The first byte of what's encrypted. */
const HELLO = 1; // receiver: I have the key. The rest is a name for the device.
const PART = 2; // sender: some of the contents
const LAST = 3; // sender: the rest of the contents
const DONE = 4; // receiver: I have it all

type Bytes = Uint8Array<ArrayBuffer>;
type Role = 'sender' | 'receiver';

export class TransferError extends Error {}

// ---- The code

const toBase64 = (bytes: Bytes): string => btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(''));
const fromBase64 = (text: string): Bytes => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
const toBase64Url = (bytes: Bytes): string => toBase64(bytes).replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
const fromBase64Url = (text: string): Bytes => fromBase64(text.replaceAll('-', '+').replaceAll('_', '/'));

export const formatCode = (session: string, key: Bytes): string => `${VERSION}.${session}.${toBase64Url(key)}`;

export function parseCode(code: string): { session: string; key: Bytes } {
  const [, version, session, key] = /^(\d+)\.([A-Za-z0-9_-]{22})\.([A-Za-z0-9_-]{43})$/.exec(code.trim()) ?? [];
  if (!version) throw new TransferError("That isn't a transfer code");
  if (version !== VERSION) throw new TransferError('That code is from a newer version');
  return { session, key: fromBase64Url(key) };
}

// ---- Encrypting

const utf8 = (text: string): Bytes => new TextEncoder().encode(text) as Bytes;

/** Encrypts, or decrypts, what one of the two devices says. Each message can only be used once, in order. */
export class Cipher {
  readonly #key: CryptoKey;
  #count = 0;

  private constructor(key: CryptoKey) { this.#key = key; }

  static async for(role: Role, session: string, key: Bytes): Promise<Cipher> {
    const secret = await crypto.subtle.importKey('raw', key, 'HKDF', false, ['deriveKey']);
    const derive = { name: 'HKDF', hash: 'SHA-256', salt: utf8(session), info: utf8(`srv-transfer-${VERSION} ${role}`) };
    return new Cipher(await crypto.subtle.deriveKey(derive, secret, { name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']));
  }

  #next() {
    const iv = new Uint8Array(12);
    new DataView(iv.buffer).setBigUint64(4, BigInt(this.#count++));
    return { name: 'AES-GCM', iv };
  }

  async encrypt(kind: number, contents: Bytes): Promise<string> {
    const plain = new Uint8Array(1 + contents.length);
    plain[0] = kind;
    plain.set(contents, 1);
    return toBase64(new Uint8Array(await crypto.subtle.encrypt(this.#next(), this.#key, plain)));
  }

  async decrypt(data: string): Promise<{ kind: number; contents: Bytes }> {
    let plain: Bytes;
    try {
      plain = new Uint8Array(await crypto.subtle.decrypt(this.#next(), this.#key, fromBase64(data)));
    } catch {
      // Someone without the key, or something changed, repeated or left out on the way.
      throw new TransferError("The other device couldn't be trusted, so nothing more was sent");
    }
    return { kind: plain[0], contents: plain.subarray(1) };
  }
}

// ---- Talking to the server

/**
 * Messages from the server, in two lanes. `sent` is about what this device said and everything else is
 * about the other one, and an answer from the other device can arrive before the `sent` for what it's
 * answering.
 */
class Connection {
  readonly #socket: WebSocket;
  readonly #lanes = { sent: new Lane(), rest: new Lane() };

  private constructor(socket: WebSocket) {
    this.#socket = socket;
    const tooLong = setTimeout(() => this.#end(new TransferError('That took too long. Start again')), SESSION_SECONDS * 1000);
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(String(data)) as FromServer;
      if (message.type === 'sent') this.#lanes.sent.put(message);
      else if (message.type === 'error') this.#end(new TransferError(message.message));
      else if (message.type === 'left') this.#end(new TransferError('The other device left'));
      else this.#lanes.rest.put(message);
    };
    socket.onclose = () => { clearTimeout(tooLong); this.#end(new TransferError('The connection closed')); };
  }

  static open(url: string): Promise<Connection> {
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(url);
      const connection = new Connection(socket);
      socket.onopen = () => resolve(connection);
      socket.onerror = () => reject(new TransferError("The transfer server couldn't be reached"));
    });
  }

  #end(why: Error): void {
    this.#lanes.sent.end(why);
    this.#lanes.rest.end(why);
    this.close();
  }

  say(message: FromClient): void { this.#socket.send(JSON.stringify(message)); }

  /** The next message about the other device, which has to be of this type. */
  async expect<T extends FromServer['type']>(type: T): Promise<Extract<FromServer, { type: T }>> {
    const message = await this.#lanes.rest.take();
    if (message.type === type) return message as Extract<FromServer, { type: T }>;
    this.close();
    throw new TransferError(`The transfer server said "${message.type}" instead of "${type}"`);
  }

  /** Sends, then waits until it's been passed on, as messages sent together can arrive in any order. */
  async send(data: string): Promise<void> {
    this.say({ action: 'send', data });
    await this.#lanes.sent.take();
  }

  close(): void { this.#socket.close(); }
}

/** What's arrived, until it's asked for. Whatever arrived before the end can still be taken. */
class Lane {
  readonly #arrived: FromServer[] = [];
  #waiting: { resolve(message: FromServer): void; reject(e: Error): void } | null = null;
  #over: Error | null = null;

  put(message: FromServer): void {
    if (this.#waiting) { this.#waiting.resolve(message); this.#waiting = null; } else this.#arrived.push(message);
  }

  end(why: Error): void {
    this.#over ??= why;
    this.#waiting?.reject(this.#over);
    this.#waiting = null;
  }

  take(): Promise<FromServer> {
    const message = this.#arrived.shift();
    if (message) return Promise.resolve(message);
    if (this.#over) return Promise.reject(this.#over);
    return new Promise((resolve, reject) => { this.#waiting = { resolve, reject }; });
  }
}

// ---- Transferring

/** Something waiting to be sent to whoever has the code. */
export interface Offer {
  /** Show this to the other device, and nothing else. Whoever has it can take what's sent. */
  code: string;
  /** In seconds since the Unix epoch. */
  expiresAt: number;
  /**
   * Waits for the other device, giving what it calls itself. Ask the person whether that's the one they
   * meant before calling `send`: it isn't proof of anything.
   */
  joined(): Promise<string>;
  /** Sends it all, resolving once the other device says it has it. */
  send(contents: Uint8Array): Promise<void>;
  cancel(): void;
}

export async function offer(url: string): Promise<Offer> {
  const connection = await Connection.open(url);
  connection.say({ action: 'create' });
  const { session, expires_at } = await connection.expect('created');
  const key = crypto.getRandomValues(new Uint8Array(32));
  const [ours, theirs] = await Promise.all([Cipher.for('sender', session, key), Cipher.for('receiver', session, key)]);

  /** The next thing the other device says. */
  const hear = async (expected: number): Promise<Bytes> => {
    try {
      const { kind, contents } = await theirs.decrypt((await connection.expect('data')).data);
      if (kind !== expected) throw new TransferError('The other device said something unexpected');
      return contents;
    } catch (e) {
      connection.close();
      throw e;
    }
  };

  let trusted = false;
  return {
    code: formatCode(session, key),
    expiresAt: expires_at,
    async joined() {
      await connection.expect('joined');
      const name = new TextDecoder().decode(await hear(HELLO)).slice(0, 64);
      trusted = true;
      return name;
    },
    async send(contents) {
      if (!trusted) throw new TransferError('Nobody has joined yet');
      if (contents.length > MAX_CONTENTS) throw new TransferError("That's too much to send at once");
      const bytes = Uint8Array.from(contents);
      let at = 0;
      do {
        const part = bytes.subarray(at, at + CHUNK);
        at += CHUNK;
        const last = at >= bytes.length;
        const sending = connection.send(await ours.encrypt(last ? LAST : PART, part));
        // The other device can have it all, say so and leave before the server says this was sent. If it
        // didn't, then hearing from it fails as well.
        await (last ? sending.catch(() => {}) : sending);
      } while (at < bytes.length);
      await hear(DONE);
      connection.close();
    },
    cancel: () => connection.close(),
  };
}

/** Takes what's on offer. `name` is what this device is called, to show on the other. */
export async function receive(url: string, code: string, name: string): Promise<Uint8Array> {
  const { session, key } = parseCode(code);
  const connection = await Connection.open(url);
  try {
    const [ours, theirs] = await Promise.all([Cipher.for('receiver', session, key), Cipher.for('sender', session, key)]);
    connection.say({ action: 'join', session });
    await connection.expect('joined');
    await connection.send(await ours.encrypt(HELLO, utf8(name)));

    const parts: Bytes[] = [];
    let size = 0;
    for (;;) {
      const { kind, contents } = await theirs.decrypt((await connection.expect('data')).data);
      if (kind !== PART && kind !== LAST) throw new TransferError('The other device said something unexpected');
      parts.push(contents);
      size += contents.length;
      if (size > MAX_CONTENTS) throw new TransferError('The other device sent too much');
      if (kind === LAST) break;
    }
    // It's all here, so it doesn't matter if the other device leaves as soon as it hears that.
    await connection.send(await ours.encrypt(DONE, new Uint8Array())).catch(() => {});

    const whole = new Uint8Array(size);
    let at = 0;
    for (const part of parts) { whole.set(part, at); at += part.length; }
    return whole;
  } finally {
    connection.close();
  }
}
