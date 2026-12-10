// A feed publishes its owner's key as decimal modulus and exponent. To tell whether you own a
// feed, rebuild the key's SubjectPublicKeyInfo DER, whose SHA-256 is the account fingerprint.
const RSA_ENCRYPTION_ALG = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];

function derLength(n: number): number[] {
  if (n < 0x80) return [n];
  const bytes: number[] = [];
  for (let v = n; v > 0; v = Math.floor(v / 256)) bytes.unshift(v % 256);
  return [0x80 | bytes.length, ...bytes];
}

function derInteger(decimal: string): number[] {
  let hex = BigInt(decimal).toString(16);
  if (hex.length % 2) hex = `0${hex}`;
  const bytes: number[] = [];
  for (let i = 0; i < hex.length; i += 2) bytes.push(parseInt(hex.slice(i, i + 2), 16));
  if (bytes[0] & 0x80) bytes.unshift(0); // Keep it positive.
  return [0x02, ...derLength(bytes.length), ...bytes];
}

const sequence = (content: number[]): number[] => [0x30, ...derLength(content.length), ...content];

/** The SPKI DER of an RSA public key given in decimal. */
export function spkiDer(modulus: string, exponent: string): Uint8Array {
  const rsaKey = sequence([...derInteger(modulus), ...derInteger(exponent)]);
  const bitString = [0x03, ...derLength(rsaKey.length + 1), 0x00, ...rsaKey];
  return Uint8Array.from(sequence([...RSA_ENCRYPTION_ALG, ...bitString]));
}

/** A short form for display, like `3f2a…c91d`. */
export function shortFingerprint(fingerprint: string): string {
  return fingerprint.length > 8 ? `${fingerprint.slice(0, 4)}…${fingerprint.slice(-4)}` : fingerprint;
}
