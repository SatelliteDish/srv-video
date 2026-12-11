// Native crypto wherever it's available. Expo Go can't load it, as it only includes the Expo
// SDK's native code, so it uses the JavaScript version. Each is required only when it's chosen,
// because even importing the native one fails without its native code.
/* eslint-disable @typescript-eslint/no-require-imports */
import { TurboModuleRegistry } from 'react-native';

import type { CryptoImpl } from './jsCrypto';

export type { KeyPair } from './nativeCrypto';

/**
 * Whether the native library's code is missing from this binary, as in Expo Go, where key
 * generation is much slower. QuickBase64 is the first native module it loads.
 */
export const usingJsCrypto = TurboModuleRegistry.get('QuickBase64') === null;

let chosen: CryptoImpl | null = null;

function impl(): CryptoImpl {
  if (chosen) return chosen;
  if (usingJsCrypto) {
    const { createJsCrypto } = require('./jsCrypto') as typeof import('./jsCrypto');
    const { getRandomBytes } = require('expo-crypto') as typeof import('expo-crypto');
    chosen = createJsCrypto(getRandomBytes);
  } else {
    chosen = require('./nativeCrypto') as typeof import('./nativeCrypto');
  }
  return chosen;
}

export const generateKey: CryptoImpl['generateKey'] = () => impl().generateKey();
export const importKey: CryptoImpl['importKey'] = (pem) => impl().importKey(pem);
export const signPss: CryptoImpl['signPss'] = (pem, message) => impl().signPss(pem, message);
export const sha256Hex: CryptoImpl['sha256Hex'] = (data) => impl().sha256Hex(data);
export const hkdfSha256: CryptoImpl['hkdfSha256'] = (key, salt, info) => impl().hkdfSha256(key, salt, info);
export const gcmEncrypt: CryptoImpl['gcmEncrypt'] = (key, nonce, plain) => impl().gcmEncrypt(key, nonce, plain);
export const gcmDecrypt: CryptoImpl['gcmDecrypt'] = (key, nonce, data) => impl().gcmDecrypt(key, nonce, data);
