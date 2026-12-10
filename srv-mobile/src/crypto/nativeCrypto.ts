// Keys and signatures on a device. See account.ts for the parameters hosts verify.
import QuickCrypto from 'react-native-quick-crypto';

import { PSS_SALT_BYTES } from './account';

// The library's Node-style surface; its bundled types don't cover all the overloads used here.
const crypto = QuickCrypto as unknown as {
  constants: { RSA_PKCS1_PSS_PADDING: number };
  createSign(algorithm: string): { update(data: string): void; sign(options: object, encoding: 'base64'): string };
  createHash(algorithm: string): { update(data: Uint8Array | string): { digest(encoding: 'hex'): string } };
  createPrivateKey(pem: string): { asymmetricKeyType?: string };
  createPublicKey(key: unknown): { export(options: { type: 'spki'; format: 'pem' | 'der' }): string | Uint8Array };
  generateKeyPair(type: 'rsa', options: object, callback: (error: unknown, publicKey: string, privateKey: string) => void): void;
};

const KEY_BITS = 2048;

export interface KeyPair { privateKeyPem: string; publicKeyPem: string; fingerprint: string }

export const sha256Hex = (data: Uint8Array | string): string => crypto.createHash('sha256').update(data).digest('hex');

function describe(privateKeyPem: string): KeyPair {
  const pub = crypto.createPublicKey(crypto.createPrivateKey(privateKeyPem));
  const publicKeyPem = (pub.export({ type: 'spki', format: 'pem' }) as string).replace(/\r/g, '');
  return { privateKeyPem, publicKeyPem, fingerprint: sha256Hex(pub.export({ type: 'spki', format: 'der' }) as Uint8Array) };
}

export function generateKey(): Promise<KeyPair> {
  return new Promise((resolve, reject) => {
    crypto.generateKeyPair('rsa', {
      modulusLength: KEY_BITS, publicExponent: 65537,
      publicKeyEncoding: { type: 'spki', format: 'pem' },
      privateKeyEncoding: { type: 'pkcs8', format: 'pem' },
    }, (error, _publicKey, privateKey) => {
      if (error) reject(error instanceof Error ? error : new Error(String(error)));
      else resolve(describe(privateKey));
    });
  });
}

/** Reads a PKCS#8 PEM, the form the desktop app exports. Throws if it isn't an RSA private key. */
export function importKey(pem: string): KeyPair {
  const clean = pem.replace(/\r/g, '').trim() + '\n';
  if (!clean.startsWith('-----BEGIN PRIVATE KEY-----')) {
    throw new Error("That isn't an exported srv account: expected a PKCS#8 private key (BEGIN PRIVATE KEY).");
  }
  let pair: KeyPair;
  try {
    if (crypto.createPrivateKey(clean).asymmetricKeyType !== 'rsa') throw new Error('not RSA');
    pair = describe(clean);
  } catch {
    throw new Error("That file isn't a usable srv account key.");
  }
  return pair;
}

export function signPss(privateKeyPem: string, message: string): string {
  const signer = crypto.createSign('SHA256');
  signer.update(message);
  return signer.sign({ key: privateKeyPem, padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: PSS_SALT_BYTES }, 'base64');
}
