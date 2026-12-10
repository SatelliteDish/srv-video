// An Account backed by Node's crypto, for tests. Uses the same parameters as nativeCrypto.ts.
import crypto from 'node:crypto';

import { PSS_SALT_BYTES, type Account } from '../src/crypto/account';

export function nodeAccount(privatePem: string, username: string | null = null): Account {
  const key = crypto.createPrivateKey(privatePem);
  const pub = crypto.createPublicKey(key);
  return {
    publicKeyPem: pub.export({ type: 'spki', format: 'pem' }) as string,
    fingerprint: crypto.createHash('sha256').update(pub.export({ type: 'spki', format: 'der' })).digest('hex'),
    username,
    sign: (message) =>
      crypto.sign('sha256', Buffer.from(message, 'utf8'), {
        key, padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: PSS_SALT_BYTES,
      }).toString('base64'),
  };
}

export const newAccount = (username: string | null = null): Account => {
  const { privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
  return nodeAccount(privateKey.export({ type: 'pkcs8', format: 'pem' }) as string, username);
};
