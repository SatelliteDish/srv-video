import assert from 'node:assert/strict';
import { once } from 'node:events';
import { test, type TestContext } from 'node:test';

import { WebSocket as Socket } from 'ws';

import { Cipher, MAX_CONTENTS, TransferError, offer, parseCode, receive } from '../relay/client.ts';
import { startRelay } from '../relay/local.ts';
import { MAX_DATA, MAX_TOTAL, SESSION_SECONDS, type FromServer } from '../relay/protocol.ts';

async function relay(t: TestContext, options: Parameters<typeof startRelay>[0] = {}) {
  const started = await startRelay(options);
  t.after(() => started.close());
  return started.url;
}

/** A client that says exactly what it's told to. */
async function raw(url: string) {
  const socket = new Socket(url);
  const arrived: FromServer[] = [];
  const waiting: ((message: FromServer) => void)[] = [];
  socket.on('message', (data) => {
    const message = JSON.parse(String(data)) as FromServer;
    const next = waiting.shift();
    if (next) next(message); else arrived.push(message);
  });
  await once(socket, 'open');
  const hear = () => (arrived.length ? Promise.resolve(arrived.shift()!) : new Promise<FromServer>((resolve) => waiting.push(resolve)));
  return {
    socket,
    hear,
    say: async (message: unknown) => { socket.send(typeof message === 'string' ? message : JSON.stringify(message)); return hear(); },
  };
}

async function pair(url: string) {
  const [a, b] = [await raw(url), await raw(url)];
  const created = await a.say({ action: 'create' });
  assert.equal(created.type, 'created');
  const { session } = created as Extract<FromServer, { type: 'created' }>;
  assert.deepEqual(await b.say({ action: 'join', session }), { type: 'joined' });
  assert.deepEqual(await a.hear(), { type: 'joined' });
  return { a, b, session };
}

const refusal = (message: FromServer) => (message.type === 'error' ? message.code : message.type);
const bytes = (size: number) => Uint8Array.from({ length: size }, (_, i) => (i * 7 + (i >> 8)) % 256);

// ---- The server

test('it passes messages both ways, and says when they have gone', async (t) => {
  const { a, b } = await pair(await relay(t));
  assert.deepEqual(await a.say({ action: 'send', data: 'aGk=' }), { type: 'sent' });
  assert.deepEqual(await b.hear(), { type: 'data', data: 'aGk=' });
  assert.deepEqual(await b.say({ action: 'send', data: 'eW8=' }), { type: 'sent' });
  assert.deepEqual(await a.hear(), { type: 'data', data: 'eW8=' });
});

test('it refuses what it does not understand', async (t) => {
  const a = await raw(await relay(t));
  for (const nonsense of ['', 'hello', 'null', '[]', '{}', { action: 'list' }, { action: 'join' }, { action: 'join', session: '../x' }, { action: 'send' }, { action: 'send', data: '<script>' }, { action: 'send', data: 5 }]) {
    assert.equal(refusal(await a.say(nonsense)), 'bad-message', JSON.stringify(nonsense));
  }
  assert.equal(refusal(await a.say({ action: 'send', data: 'A'.repeat(MAX_DATA + 4) })), 'too-large');
});

test('nothing can be sent without someone to send it to', async (t) => {
  const a = await raw(await relay(t));
  assert.equal(refusal(await a.say({ action: 'send', data: 'aGk=' })), 'not-found');
  await a.say({ action: 'create' });
  assert.equal(refusal(await a.say({ action: 'create' })), 'in-session');
  assert.equal(refusal(await a.say({ action: 'send', data: 'aGk=' })), 'not-joined');
});

test('a third device is told the same as one that guessed', async (t) => {
  const url = await relay(t);
  const { session } = await pair(url);
  const c = await raw(url);
  const taken = await c.say({ action: 'join', session });
  assert.equal(refusal(taken), 'not-found');
  assert.deepEqual(await c.say({ action: 'join', session: 'A'.repeat(22) }), taken);
});

test('when one leaves, the other is told and the session is over', async (t) => {
  const url = await relay(t);
  const { a, b, session } = await pair(url);
  a.socket.close();
  assert.deepEqual(await b.hear(), { type: 'left' });
  assert.equal(refusal(await b.say({ action: 'send', data: 'aGk=' })), 'not-found');
  assert.equal(refusal(await (await raw(url)).say({ action: 'join', session })), 'not-found');
});

test('sessions stop after their time, and after passing on enough', async (t) => {
  let now = 1_000_000;
  const { a, b } = await pair(await relay(t, { clock: () => now }));
  const data = 'A'.repeat(MAX_DATA);
  for (let sent = 0; sent + MAX_DATA <= MAX_TOTAL; sent += MAX_DATA) assert.equal((await a.say({ action: 'send', data })).type, 'sent');
  assert.equal(refusal(await a.say({ action: 'send', data })), 'limit');
  b.socket.removeAllListeners('message');

  const later = await pair(await relay(t, { clock: () => now }));
  now += SESSION_SECONDS;
  assert.equal(refusal(await later.a.say({ action: 'send', data: 'aGk=' })), 'not-found');
});

// ---- The client

test('a whole transfer, of any size, without the server seeing any of it', async (t) => {
  const seen: string[] = [];
  const url = await relay(t, { seen: (text) => seen.push(text) });
  const secret = new TextEncoder().encode(`-----BEGIN PRIVATE KEY-----${'very secret '.repeat(3000)}`);
  for (const contents of [secret, new Uint8Array(), bytes(1), bytes(16 * 1024), bytes(16 * 1024 + 1), bytes(MAX_CONTENTS)]) {
    const offered = await offer(url);
    const received = receive(url, offered.code, "Michael's phone 📱");
    assert.equal(await offered.joined(), "Michael's phone 📱");
    await offered.send(contents);
    assert.deepEqual(Buffer.from(await received), Buffer.from(contents));

    const everything = seen.join('\n');
    const key = offered.code.split('.')[2];
    assert.ok(seen.length > 4 && !everything.includes(key) && !everything.includes(Buffer.from(key, 'base64url').toString('base64')));
    const data = seen.flatMap((text) => (JSON.parse(text) as { data?: string }).data ?? []).map((d) => Buffer.from(d, 'base64').toString('latin1')).join('');
    assert.ok(!data.includes('PRIVATE KEY') && !data.includes('very secret') && !data.includes('Michael'));
    seen.length = 0;
  }
});

test("a transfer that finished isn't a failure if the other device is already gone", async (t) => {
  // Says that something was sent as late as it can: after the other device has answered, or left.
  const url = await relay(t, { slowSent: 60 });
  const offered = await offer(url);
  const received = receive(url, offered.code, 'Phone');
  await offered.joined();
  await offered.send(bytes(20_000));
  assert.deepEqual(Buffer.from(await received), Buffer.from(bytes(20_000)));
});

test('someone who knows the session but not the key gets nothing', async (t) => {
  const seen: string[] = [];
  const url = await relay(t, { seen: (text) => seen.push(text) });
  const offered = await offer(url);
  const { session } = parseCode(offered.code);
  const outsider = receive(url, `1.${session}.${'A'.repeat(43)}`, 'Trust me');
  await Promise.all([assert.rejects(offered.joined(), /couldn't be trusted/), assert.rejects(outsider, TransferError)]);
  await assert.rejects(offered.send(bytes(10)), TransferError);
  assert.equal(seen.filter((text) => text.includes('"action":"send"')).length, 1, 'only what the outsider said');
});

test('nothing is sent before someone joins', async (t) => {
  const offered = await offer(await relay(t));
  await assert.rejects(offered.send(bytes(10)), /Nobody has joined/);
  offered.cancel();
});

test('either side hears if the other gives up', async (t) => {
  const url = await relay(t);
  const first = await offer(url);
  const receiving = receive(url, first.code, 'Phone');
  await first.joined();
  first.cancel();
  await assert.rejects(receiving, /left/);

  const { a, b } = await pair(url);
  b.socket.close();
  assert.deepEqual(await a.hear(), { type: 'left' });
  await assert.rejects(receive(url, first.code, 'Phone'), /isn't available/);
});

test('messages only work once, in order, unchanged, and from who they claim to be', async () => {
  const key = crypto.getRandomValues(new Uint8Array(32));
  const session = 'A'.repeat(22);
  const make = (role: 'sender' | 'receiver') => Cipher.for(role, session, key);
  const from = await make('sender');
  const [one, two] = [await from.encrypt(2, bytes(5) as Uint8Array<ArrayBuffer>), await from.encrypt(3, bytes(6) as Uint8Array<ArrayBuffer>)];

  const good = await make('sender');
  assert.equal((await good.decrypt(one)).kind, 2);
  assert.equal((await good.decrypt(two)).kind, 3);

  const changed = Buffer.from(one, 'base64');
  changed[0] ^= 1;
  for (const [why, role, messages] of [
    ['repeated', 'sender', [one, one]],
    ['out of order', 'sender', [two]],
    ['changed', 'sender', [changed.toString('base64')]],
    ['sent back to where it came from', 'receiver', [one]],
    ['not base64', 'sender', ['%%%']],
  ] as const) {
    const cipher = await make(role);
    for (const message of messages.slice(0, -1)) await cipher.decrypt(message);
    await assert.rejects(cipher.decrypt(messages.at(-1)!), TransferError, why);
  }
});

/** These are on the site, for checking other implementations, and the apps are tested against the same file. Changing them means a new version. */
test('the published example values', async () => {
  const key = Uint8Array.from({ length: 32 }, (_, i) => i);
  const session = 'AAAAAAAAAAAAAAAAAAAAAA';
  const { default: examples } = await import('../../core/src/transfer/examples.json', { with: { type: 'json' } });
  assert.equal(examples.code, `1.${session}.${Buffer.from(key).toString('base64url')}`);
  assert.deepEqual(parseCode(examples.code), { session, key });
  const text = (value: string) => new TextEncoder().encode(value) as Uint8Array<ArrayBuffer>;
  const receiver = await Cipher.for('receiver', session, key);
  const sender = await Cipher.for('sender', session, key);
  assert.equal(await receiver.encrypt(1, text('Phone')), examples.hello);
  assert.equal(await sender.encrypt(2, text('Hello, ')), examples.part);
  assert.equal(await sender.encrypt(3, text('world')), examples.last);
  assert.equal(await receiver.encrypt(4, new Uint8Array()), examples.done);
});

test('codes that are not codes', () => {
  for (const bad of ['', 'hello', '1.short.short', `1.${'A'.repeat(22)}`, `https://srv-video.org/${'A'.repeat(60)}`]) assert.throws(() => parseCode(bad), /isn't a transfer code/);
  assert.throws(() => parseCode(`2.${'A'.repeat(22)}.${'A'.repeat(43)}`), /newer version/);
});
