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
}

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
    fingerprint: sha256Hex(Uint8Array.from(asn1.toDer(pki.publicKeyToAsn1(pub)).getBytes(), (c) => c.charCodeAt(0))),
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
  };
}
