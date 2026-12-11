// The JavaScript implementation, checked against Node's crypto, which uses the same OpenSSL
// behaviour as native builds. Hosts must not be able to tell them apart.
import crypto from 'node:crypto';

import { PSS_SALT_BYTES } from '../src/crypto/account';
import { createJsCrypto, sha256Hex } from '../src/crypto/jsCrypto';

const js = createJsCrypto((count) => new Uint8Array(crypto.randomBytes(count)));
const { privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
const pem = privateKey.export({ type: 'pkcs8', format: 'pem' }) as string;
const pub = crypto.createPublicKey(privateKey);
const pss = { padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: PSS_SALT_BYTES };

const verify = (signature: string, message: string, key: crypto.KeyObject = pub) =>
  crypto.verify('sha256', Buffer.from(message, 'utf8'), { key, ...pss }, Buffer.from(signature, 'base64'));

const MESSAGES = ['srv-auth-v1\nhost:8080\nnonce', 'héllo 😀\nsecond line', ''];

describe('signatures', () => {
  test.each(MESSAGES)('Node verifies %j', (message) => {
    expect(verify(js.signPss(pem, message), message)).toBe(true);
  });
  test('use exactly a 32-byte salt', () => {
    const signature = js.signPss(pem, 'x');
    expect(crypto.verify('sha256', Buffer.from('x'), { key: pub, padding: pss.padding, saltLength: 33 }, Buffer.from(signature, 'base64'))).toBe(false);
  });
  test('are randomised, full length and unwrapped base64', () => {
    const [a, b] = [js.signPss(pem, 'x'), js.signPss(pem, 'x')];
    expect(a).not.toBe(b);
    expect(Buffer.from(a, 'base64').length).toBe(256);
    expect(a).toMatch(/^[A-Za-z0-9+/]+=*$/);
  });
  test('stay the same length, however the numbers come out', () => {
    for (let i = 0; i < 20; i++) expect(Buffer.from(js.signPss(pem, `m${i}`), 'base64').length).toBe(256);
  });
  test('draw every random byte from the given source', () => {
    let drawn = 0;
    const counting = createJsCrypto((count) => { drawn += count; return new Uint8Array(crypto.randomBytes(count)); });
    counting.signPss(pem, 'x');
    expect(drawn).toBe(PSS_SALT_BYTES);
  });
});

describe('importing', () => {
  test('gives the same public key and fingerprint as Node', () => {
    const pair = js.importKey(pem);
    expect(pair.publicKeyPem).toBe(pub.export({ type: 'spki', format: 'pem' }));
    expect(pair.fingerprint).toBe(crypto.createHash('sha256').update(pub.export({ type: 'spki', format: 'der' })).digest('hex'));
    expect(pair.privateKeyPem).toBe(pem);
  });
  test('accepts CRLF, and stores LF', () => {
    const pair = js.importKey(pem.replace(/\n/g, '\r\n'));
    expect(pair.privateKeyPem).toBe(pem);
    expect(pair.publicKeyPem).not.toContain('\r');
  });
  test('rejects what is not a PKCS#8 RSA key', () => {
    expect(() => js.importKey('hello')).toThrow(/PKCS#8/);
    expect(() => js.importKey(privateKey.export({ type: 'pkcs1', format: 'pem' }) as string)).toThrow(/PKCS#8/);
    expect(() => js.importKey(pub.export({ type: 'spki', format: 'pem' }) as string)).toThrow(/PKCS#8/);
    expect(() => js.importKey('-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n')).toThrow(/usable/);
    const ec = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' }).privateKey.export({ type: 'pkcs8', format: 'pem' }) as string;
    expect(() => js.importKey(ec)).toThrow(/usable/);
  });
});

test('generated keys work in Node, and use the given random source', async () => {
  let drawn = 0;
  const counting = createJsCrypto((count) => { drawn += count; return new Uint8Array(crypto.randomBytes(count)); });
  const pair = await counting.generateKey();
  expect(drawn).toBeGreaterThan(0);
  expect(pair.privateKeyPem.startsWith('-----BEGIN PRIVATE KEY-----\n')).toBe(true);
  expect(pair.privateKeyPem).not.toContain('\r');
  expect(pair.publicKeyPem.startsWith('-----BEGIN PUBLIC KEY-----\n')).toBe(true);
  const key = crypto.createPrivateKey(pair.privateKeyPem);
  const derived = crypto.createPublicKey(key);
  expect((key.asymmetricKeyDetails ?? {}).modulusLength).toBe(2048);
  expect((key.asymmetricKeyDetails ?? {}).publicExponent).toBe(65537n);
  expect(derived.export({ type: 'spki', format: 'pem' })).toBe(pair.publicKeyPem);
  expect(pair.fingerprint).toBe(crypto.createHash('sha256').update(derived.export({ type: 'spki', format: 'der' })).digest('hex'));
  expect(verify(counting.signPss(pair.privateKeyPem, 'x'), 'x', derived)).toBe(true);
}, 120_000);

test('hashes match Node, for text and bytes', () => {
  const sha = (d: string | Uint8Array) => crypto.createHash('sha256').update(d).digest('hex');
  expect(sha256Hex('héllo 😀')).toBe(sha('héllo 😀'));
  const bytes = new Uint8Array(crypto.randomBytes(300));
  expect(sha256Hex(bytes)).toBe(sha(bytes));
});
