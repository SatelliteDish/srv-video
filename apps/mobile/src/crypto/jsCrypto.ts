// Keys and signatures in pure JavaScript, for Expo Go, which can't load nativeCrypto.ts. Hosts
// can't tell the difference: both must follow the parameters in account.ts, and
// test/crypto.test.ts checks this one against Node's crypto.
import forge from 'node-forge';

import { PSS_SALT_BYTES } from './account';
import type { KeyPair } from './nativeCrypto';

const { asn1, md, mgf, pki, pss, util } = forge;

const KEY_BITS = 2048;

/** How long key generation works before letting the app handle touches and draw. */
const SLICE_MS = 40;

// Not in forge's type definitions.
const rsaSteps = pki.rsa as unknown as {
  createKeyPairGenerationState(bits: number, e: number, options: { prng: { getBytesSync(count: number): string } }): { keys?: forge.pki.rsa.KeyPair };
  stepKeyPairGenerationState(state: object, milliseconds: number): boolean;
};

export interface CryptoImpl {
  generateKey(): Promise<KeyPair>;
  importKey(pem: string): KeyPair;
  signPss(privateKeyPem: string, message: string): string;
  sha256Hex(data: Uint8Array | string): string;
  /** 32 bytes. */
  hkdfSha256(key: Uint8Array, salt: string, info: string): Uint8Array;
  /** AES-256-GCM. The result ends with the 16-byte tag. */
  gcmEncrypt(key: Uint8Array, nonce: Uint8Array, plain: Uint8Array): Uint8Array;
  /** Throws if it wasn't encrypted with this key and nonce, or has been changed. */
  gcmDecrypt(key: Uint8Array, nonce: Uint8Array, data: Uint8Array): Uint8Array;
}

/** How long AES-GCM's tag is. */
export const TAG_BYTES = 16;

const fromBinary = (binary: string): Uint8Array => Uint8Array.from(binary, (c) => c.charCodeAt(0));

const hmac = (key: string, data: string): string => {
  const mac = forge.hmac.create();
  mac.start('sha256', key);
  mac.update(data);
  return mac.digest().getBytes();
};

const toBinary = (bytes: Uint8Array): string => {
  let out = '';
  for (const byte of bytes) out += String.fromCharCode(byte);
  return out;
};

export function sha256Hex(data: Uint8Array | string): string {
  const digest = md.sha256.create();
  if (typeof data === 'string') digest.update(data, 'utf8');
  else digest.update(toBinary(data));
  return digest.digest().toHex();
}

/** forge writes CRLF, and hosts and the desktop use LF. */
const lf = (pem: string) => pem.replace(/\r/g, '').trim() + '\n';

function describe(privateKeyPem: string, key: forge.pki.rsa.PrivateKey): KeyPair {
  const pub = pki.rsa.setPublicKey(key.n, key.e);
  return {
    privateKeyPem,
    publicKeyPem: lf(pki.publicKeyToPem(pub)),
    fingerprint: sha256Hex(fromBinary(asn1.toDer(pki.publicKeyToAsn1(pub)).getBytes())),
  };
}

const toPkcs8 = (key: forge.pki.rsa.PrivateKey) => lf(pki.privateKeyInfoToPem(pki.wrapRsaPrivateKey(pki.privateKeyToAsn1(key))));

/**
 * `randomBytes` must be a secure source. forge's own generator isn't used, as it has no good
 * source of entropy in React Native.
 */
export function createJsCrypto(randomBytes: (count: number) => Uint8Array): CryptoImpl {
  const prng = { getBytesSync: (count: number) => toBinary(randomBytes(count)) };
  // Parsing a key is slow in JavaScript, and an account signs with the same one each time.
  const parsed = new Map<string, forge.pki.rsa.PrivateKey>();
  const parse = (pem: string) => {
    let key = parsed.get(pem);
    if (!key) {
      key = pki.privateKeyFromPem(pem) as forge.pki.rsa.PrivateKey;
      parsed.set(pem, key);
    }
    return key;
  };

  return {
    sha256Hex,

    generateKey: () => new Promise((resolve, reject) => {
      const state = rsaSteps.createKeyPairGenerationState(KEY_BITS, 0x10001, { prng });
      const step = () => {
        try {
          if (!rsaSteps.stepKeyPairGenerationState(state, SLICE_MS)) { setTimeout(step, 0); return; }
          const { privateKey } = state.keys!;
          resolve(describe(toPkcs8(privateKey), privateKey));
        } catch (e) {
          reject(e instanceof Error ? e : new Error(String(e)));
        }
      };
      setTimeout(step, 0);
    }),

    importKey(pem) {
      const clean = lf(pem);
      if (!clean.startsWith('-----BEGIN PRIVATE KEY-----')) {
        throw new Error("That isn't an exported srv account: expected a PKCS#8 private key (BEGIN PRIVATE KEY).");
      }
      try {
        return describe(clean, parse(clean));
      } catch {
        throw new Error("That file isn't a usable srv account key.");
      }
    },

    signPss(privateKeyPem, message) {
      const digest = md.sha256.create();
      digest.update(message, 'utf8');
      const scheme = pss.create({ md: md.sha256.create(), mgf: mgf.mgf1.create(md.sha256.create()), saltLength: PSS_SALT_BYTES, prng });
      return util.encode64(parse(privateKeyPem).sign(digest, scheme));
    },

    // One round is enough, as a SHA-256 hash is as long as what's wanted.
    hkdfSha256: (key, salt, info) => fromBinary(hmac(hmac(util.encodeUtf8(salt), toBinary(key)), `${util.encodeUtf8(info)}\x01`)),

    gcmEncrypt(key, nonce, plain) {
      const cipher = forge.cipher.createCipher('AES-GCM', util.createBuffer(toBinary(key)));
      cipher.start({ iv: toBinary(nonce), tagLength: TAG_BYTES * 8 });
      cipher.update(util.createBuffer(toBinary(plain)));
      cipher.finish();
      return fromBinary(cipher.output.getBytes() + cipher.mode.tag.getBytes());
    },

    gcmDecrypt(key, nonce, data) {
      if (data.length < TAG_BYTES) throw new Error('Too short to be encrypted');
      const decipher = forge.cipher.createDecipher('AES-GCM', util.createBuffer(toBinary(key)));
      decipher.start({ iv: toBinary(nonce), tagLength: TAG_BYTES * 8, tag: util.createBuffer(toBinary(data.subarray(-TAG_BYTES))) });
      decipher.update(util.createBuffer(toBinary(data.subarray(0, -TAG_BYTES))));
      if (!decipher.finish()) throw new Error("This can't be decrypted");
      return fromBinary(decipher.output.getBytes());
    },
  };
}
