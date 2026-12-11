// Takes what another device is sending, through a server that can't read it. The protocol is written up at
// https://srv-video.org/transfer, and this does the same as core/src/transfer. It isn't part of the spec.
import type { CryptoImpl } from '../crypto/jsCrypto';
import { TransferError, fromBase64, toBase64, type TransferLink } from './link';

/** The most that another device can send. */
const MAX_BYTES = 1024 * 1024;
/** How long the server keeps a session. */
const SESSION_MS = 10 * 60 * 1000;
const CONNECT_MS = 15_000;
const VERSION = 1;

/** The first byte of what's encrypted. */
const HELLO = 1;
const PART = 2;
const LAST = 3;
const DONE = 4;

export type TransferCrypto = Pick<CryptoImpl, 'hkdfSha256' | 'gcmEncrypt' | 'gcmDecrypt'>;

/** The parts of `WebSocket` this uses, so that tests can stand in for it. */
export interface Socket {
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: (() => void) | null;
  onclose: (() => void) | null;
  send(text: string): void;
  close(): void;
}

/** Encrypts, or decrypts, what one of the two devices says. Each message counts, so none can be repeated or left out. */
export class Cipher {
  private readonly key: Uint8Array;
  private count = 0;

  constructor(private readonly crypto: TransferCrypto, role: 'sender' | 'receiver', { session, key }: Pick<TransferLink, 'session' | 'key'>) {
    this.key = crypto.hkdfSha256(key, session, `srv-transfer-${VERSION} ${role}`);
  }

  private nonce(): Uint8Array {
    const nonce = new Uint8Array(12);
    // Never anywhere near as many as 2^32.
    new DataView(nonce.buffer).setUint32(8, this.count++);
    return nonce;
  }

  encrypt(kind: number, contents: Uint8Array): string {
    const plain = new Uint8Array(contents.length + 1);
    plain[0] = kind;
    plain.set(contents, 1);
    return toBase64(this.crypto.gcmEncrypt(this.key, this.nonce(), plain));
  }

  decrypt(data: string): { kind: number; contents: Uint8Array } {
    const nonce = this.nonce();
    try {
      const plain = this.crypto.gcmDecrypt(this.key, nonce, fromBase64(data));
      return { kind: plain[0], contents: plain.subarray(1) };
    } catch {
      // Someone without the key, or something changed, repeated or left out on the way.
      throw new TransferError("The other device couldn't be trusted, so this stopped.");
    }
  }
}

interface Heard { type: string; data?: string; message?: string }

/** What's arrived, until it's asked for. Whatever arrived before the end can still be taken. */
class Lane {
  private readonly arrived: Heard[] = [];
  private waiting: { resolve(heard: Heard): void; reject(e: Error): void } | null = null;
  private over: Error | null = null;

  put(heard: Heard): void {
    if (this.waiting) { this.waiting.resolve(heard); this.waiting = null; } else this.arrived.push(heard);
  }

  end(why: Error): void {
    this.over ??= why;
    this.waiting?.reject(this.over);
    this.waiting = null;
  }

  take(): Promise<Heard> {
    const heard = this.arrived.shift();
    if (heard) return Promise.resolve(heard);
    if (this.over) return Promise.reject(this.over);
    return new Promise((resolve, reject) => { this.waiting = { resolve, reject }; });
  }
}

export interface Receiving {
  /** Everything the other device sent, which hasn't been checked. */
  contents: Promise<Uint8Array>;
  cancel(): void;
}

/** Takes what's on offer. `name` is what this device is called, for the person to see on the other. */
export function receive(link: TransferLink, name: string, crypto: TransferCrypto, connect: (url: string) => Socket = (url) => new WebSocket(url) as unknown as Socket): Receiving {
  // `sent` is about what this device said, and everything else is about the other one. They're kept apart,
  // as an answer can arrive before the `sent` for what it's answering.
  const sent = new Lane();
  const rest = new Lane();
  const socket = connect(link.server);
  const end = (why: string) => {
    clearTimeout(slow);
    clearTimeout(tooLong);
    const e = new TransferError(why);
    sent.end(e);
    rest.end(e);
    socket.close();
  };
  const slow = setTimeout(() => end('The transfer server took too long to answer.'), CONNECT_MS);
  const tooLong = setTimeout(() => end('That took too long. Start again with a new code.'), SESSION_MS);

  // What ends it ends every lane, so this never opening is heard about in the same way as anything else.
  socket.onopen = () => { clearTimeout(slow); rest.put({ type: 'opened' }); };
  socket.onerror = () => end("The transfer server couldn't be reached.");
  socket.onclose = () => end('The connection closed.');
  socket.onmessage = ({ data }) => {
    let heard: Heard;
    try { heard = JSON.parse(String(data)) as Heard; } catch { end("The transfer server said something that doesn't make sense."); return; }
    if (heard.type === 'sent') sent.put(heard);
    else if (heard.type === 'error') end(heard.message ?? 'The transfer server refused.');
    else if (heard.type === 'left') end('The other device left.');
    else rest.put(heard);
  };

  const expect = async (type: string): Promise<Heard> => {
    const heard = await rest.take();
    if (heard.type !== type) throw new TransferError(`The transfer server said "${heard.type}" when it shouldn't have.`);
    return heard;
  };
  const send = async (data: string) => {
    socket.send(JSON.stringify({ action: 'send', data }));
    await sent.take();
  };

  const run = async (): Promise<Uint8Array> => {
    await expect('opened');
    socket.send(JSON.stringify({ action: 'join', session: link.session }));
    await expect('joined');
    const ours = new Cipher(crypto, 'receiver', link);
    const theirs = new Cipher(crypto, 'sender', link);
    await send(ours.encrypt(HELLO, new TextEncoder().encode(name)));

    const parts: Uint8Array[] = [];
    let size = 0;
    for (let kind = PART; kind !== LAST;) {
      const part = theirs.decrypt((await expect('data')).data ?? '');
      kind = part.kind;
      if (kind !== PART && kind !== LAST) throw new TransferError('The other device said something unexpected, so this stopped.');
      parts.push(part.contents);
      size += part.contents.length;
      if (size > MAX_BYTES) throw new TransferError('The other device sent too much.');
    }
    // It's all here, so it doesn't matter if the other device leaves as soon as it hears that.
    await send(ours.encrypt(DONE, new Uint8Array())).catch(() => undefined);

    const whole = new Uint8Array(size);
    let at = 0;
    for (const part of parts) { whole.set(part, at); at += part.length; }
    return whole;
  };
  return { contents: run().finally(() => end('This is over.')), cancel: () => end('Cancelled.') };
}
