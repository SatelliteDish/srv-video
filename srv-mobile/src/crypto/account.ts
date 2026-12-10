// What the protocol needs from an account. The implementation is platform-specific: native
// crypto on devices (nativeCrypto.ts), JavaScript in Expo Go (jsCrypto.ts), Node's in tests.

/** Signing parameters every host verifies: RSASSA-PSS, SHA-256, MGF1-SHA-256, 32-byte salt. */
export const PSS_SALT_BYTES = 32;

export interface Account {
  /** SPKI PEM with LF endings: the form keys travel in over the API. */
  publicKeyPem: string;
  /** Lowercase hex SHA-256 of the SPKI DER. */
  fingerprint: string;
  username: string | null;
  /** Base64 signature of the UTF-8 bytes of `message`. */
  sign(message: string): string;
}
