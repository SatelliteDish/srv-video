import crypto from 'node:crypto';

import { createJsCrypto } from '../src/crypto/jsCrypto';
import { Cipher, receive, type Socket } from '../src/transfer/client';
import { isEmpty, parseContents } from '../src/transfer/contents';
import { DEFAULT_SERVER, isTransferServer, linkFrom, parseLink, type TransferLink } from '../src/transfer/link';
import examples from '../../../core/src/transfer/examples.json';

const js = createJsCrypto((count) => new Uint8Array(crypto.randomBytes(count)));
const text = (value: string) => new TextEncoder().encode(value);
const LINK: TransferLink = parseLink(examples.code);

describe('encryption', () => {
  test('matches the published examples, like every other implementation', () => {
    const [receiver, sender] = [new Cipher(js, 'receiver', LINK), new Cipher(js, 'sender', LINK)];
    expect(Buffer.from(js.hkdfSha256(LINK.key, LINK.session, 'srv-transfer-1 sender')).toString('hex')).toBe(examples.sender_key);
    expect(receiver.encrypt(1, text('Phone'))).toBe(examples.hello);
    expect(sender.encrypt(2, text('Hello, '))).toBe(examples.part);
    expect(sender.encrypt(3, text('world'))).toBe(examples.last);
    expect(receiver.encrypt(4, new Uint8Array())).toBe(examples.done);
  });
  test('messages work once, in order and unchanged', () => {
    const theirs = new Cipher(js, 'sender', LINK);
    expect(theirs.decrypt(examples.part)).toEqual({ kind: 2, contents: text('Hello, ') });
    expect(() => theirs.decrypt(examples.part)).toThrow(/trusted/);
    for (const bad of [examples.last, examples.hello, '', '%%', 'AAAA', `B${examples.part.slice(1)}`]) expect(() => new Cipher(js, 'sender', LINK).decrypt(bad)).toThrow(/trusted/);
  });
  test('is the same as Node, at any size', () => {
    const [key, nonce] = [crypto.randomBytes(32), crypto.randomBytes(12)];
    for (const size of [0, 1, 16, 17, 16 * 1024]) {
      const plain = new Uint8Array(crypto.randomBytes(size));
      const sealed = js.gcmEncrypt(key, nonce, plain);
      const decipher = crypto.createDecipheriv('aes-256-gcm', key, nonce).setAuthTag(sealed.slice(-16));
      expect(Buffer.concat([decipher.update(sealed.slice(0, -16)), decipher.final()]).equals(plain)).toBe(true);
      expect(Buffer.from(js.gcmDecrypt(key, nonce, sealed)).equals(plain)).toBe(true);
    }
  });
});

describe('links', () => {
  test('are read whole, or as only the code', () => {
    expect(LINK.server).toBe(DEFAULT_SERVER);
    expect(LINK.key[31]).toBe(31);
    expect(parseLink(` srv://transfer?code=${examples.code}\n`)).toEqual(LINK);
    expect(parseLink(`srv://transfer?code=${examples.code}&server=ws%3A%2F%2F192.168.1.5%3A3002`).server).toBe('ws://192.168.1.5:3002');
    expect(linkFrom(examples.code)).toEqual(LINK);
  });
  test.each(['', 'hello', 'https://srv-video.org/transfer', 'srv://transfer?', 'srv://transfer?code=%', examples.code.slice(0, 60), `${examples.code}.x`])('refuses %j', (bad) => {
    expect(() => parseLink(bad)).toThrow(/isn't a code/);
  });
  test('refuses other versions, and servers that could be anything', () => {
    expect(() => parseLink(examples.code.replace('1', '2'))).toThrow(/version/);
    expect(() => parseLink(`srv://transfer?code=${examples.code}&server=ws://relay.example`)).toThrow(/server/);
    for (const ok of ['wss://relay.example', 'ws://127.0.0.1:1', 'ws://10.0.2.2:3002', 'ws://[::1]:2', 'ws://desk.local/x']) expect(isTransferServer(ok)).toBe(true);
    for (const bad of ['ws://relay.example', 'ws://8.8.8.8', 'https://relay.example', 'wss://', 'wss://a b', 'ws://10.0.0.1@relay.example', 'ws://relay.example\\@10.0.0.1']) expect(isTransferServer(bad)).toBe(false);
  });
});

/** Plays the server and the other device, which sends `parts`. */
function other(parts: string[], { hangUp = false, refuse = false, wrongKey = false } = {}) {
  const said: Record<string, string>[] = [];
  const key = wrongKey ? { ...LINK, key: new Uint8Array(32) } : LINK;
  const [ours, theirs] = [new Cipher(js, 'sender', key), new Cipher(js, 'receiver', LINK)];
  const heard: { kind: number; contents: string }[] = [];
  const socket: Socket & { closed: boolean } = {
    onopen: null, onmessage: null, onerror: null, onclose: null, closed: false,
    close() { this.closed = true; },
    send(message) {
      const tell = (value: object) => setTimeout(() => socket.onmessage?.({ data: JSON.stringify(value) }), 0);
      const say = JSON.parse(message) as Record<string, string>;
      said.push(say);
      if (say.action === 'join') { tell(refuse ? { type: 'error', message: "That session isn't available" } : { type: 'joined' }); return; }
      const { kind, contents } = theirs.decrypt(say.data);
      heard.push({ kind, contents: new TextDecoder().decode(contents) });
      // The worst order there can be: the answer, then the other device leaving, then that it was sent.
      if (kind === 1) parts.forEach((part, i) => tell({ type: 'data', data: ours.encrypt(i === parts.length - 1 ? 3 : 2, text(part)) }));
      if (kind === 4 || hangUp) tell({ type: 'left' });
      tell({ type: 'sent' });
    },
  };
  setTimeout(() => socket.onopen?.(), 0);
  return { socket, said, heard };
}

describe('receiving', () => {
  test('takes everything, even if the other device leaves as soon as it can', async () => {
    const { socket, said, heard } = other(['{"version"', ':1}']);
    const { contents } = receive(LINK, 'My phone 📱', js, () => socket);
    expect(new TextDecoder().decode(await contents)).toBe('{"version":1}');
    expect(heard).toEqual([{ kind: 1, contents: 'My phone 📱' }, { kind: 4, contents: '' }]);
    expect(said[0]).toEqual({ action: 'join', session: LINK.session });
    expect(socket.closed).toBe(true);
  });
  test('stops if anything is wrong', async () => {
    await expect(receive(LINK, 'x', js, () => other([], { refuse: true }).socket).contents).rejects.toThrow(/isn't available/);
    await expect(receive(LINK, 'x', js, () => other(['a'], { wrongKey: true }).socket).contents).rejects.toThrow(/trusted/);
    await expect(receive(LINK, 'x', js, () => other([], { hangUp: true }).socket).contents).rejects.toThrow(/left/);
    await expect(receive(LINK, 'x', js, () => other(Array.from({ length: 70 }, () => 'a'.repeat(16 * 1024))).socket).contents).rejects.toThrow(/too much/);
    const unreachable = other([]).socket;
    const failing = receive(LINK, 'x', js, () => unreachable);
    unreachable.onerror?.();
    await expect(failing.contents).rejects.toThrow(/reached/);
  });
  test('can be cancelled', async () => {
    const { socket } = other([]);
    const { contents, cancel } = receive(LINK, 'x', js, () => socket);
    cancel();
    await expect(contents).rejects.toThrow('Cancelled');
    expect(socket.closed).toBe(true);
  });
});

describe('what arrives', () => {
  const read = (value: unknown) => parseContents(text(JSON.stringify(value)), js.importKey);
  const private_key = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs8', format: 'pem' }) as string;

  test('is read as the desktop writes it', () => {
    const follow = { url: 'https://h/feeds/a.xml', title: 'A', description: 'd', link: '', image: null };
    const contents = read({ version: 1, follows: [follow], host: 'https://h/video/', accounts: [{ name: ' Alice ', private_key }, { name: null, private_key }], something: 'new' });
    expect(contents.follows).toEqual([follow]);
    expect(contents.host).toBe('https://h/video');
    expect(contents.accounts.map((a) => a.name)).toEqual(['Alice', null]);
    expect(contents.accounts[0].fingerprint).toBe(js.importKey(private_key).fingerprint);
    expect(isEmpty(contents)).toBe(false);
    expect(isEmpty(read({ version: 1 }))).toBe(true);
  });
  test("isn't trusted", () => {
    const feed = (url: unknown) => ({ url, title: 't'.repeat(9000), image: 'file:///x' });
    const { follows, host, accounts } = read({ version: 1, host: 'javascript:x', follows: [feed('file:///etc/passwd'), feed(5), null, feed('https://ok')], accounts: [{ name: 'two\nlines', private_key }] });
    expect(follows).toEqual([{ url: 'https://ok', title: 't'.repeat(2000), description: '', link: '', image: null }]);
    expect([host, accounts[0].name]).toEqual([null, null]);
    for (const bad of [null, [], {}, { version: '1' }, { version: 2 }, { version: 1, accounts: [{ private_key: 'x' }] }, { version: 1, follows: Array(5001).fill(feed('https://a')) }]) expect(() => read(bad)).toThrow(/can't be used/);
    expect(() => parseContents(new Uint8Array([255]), js.importKey)).toThrow(/isn't srv settings/);
  });
});
