// What another device gives this one, as core/src/transfer/contents.rs writes it. The other device is
// probably this person's, but only has to have had the code, so nothing it says is trusted to make sense.
import type { KeyPair } from '../crypto/nativeCrypto';
import { nameProblem } from '../protocol/messages';
import { isWebUrl } from '../protocol/url';
import type { Follow } from '../watch/follows';
import { TransferError } from './link';

const VERSION = 1;
const MAX_FOLLOWS = 5000;
const MAX_ACCOUNTS = 100;
const MAX_TEXT = 2000;

export interface ArrivedAccount { name: string | null; privateKeyPem: string; fingerprint: string }
export interface Contents { follows: Follow[]; host: string | null; accounts: ArrivedAccount[] }

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json => typeof v === 'object' && v !== null && !Array.isArray(v);
const list = (v: unknown): Json[] => (Array.isArray(v) ? v.filter(isObject) : []);
const short = (v: unknown): string => (typeof v === 'string' ? v.slice(0, MAX_TEXT) : '');
const webUrl = (v: unknown): string | null => (typeof v === 'string' && isWebUrl(v) ? v : null);

export function parseContents(bytes: Uint8Array, importKey: (pem: string) => KeyPair): Contents {
  const invalid = (why: string) => new TransferError(`What the other device sent can't be used: ${why}.`);
  let value: unknown;
  try { value = JSON.parse(new TextDecoder().decode(bytes)); } catch { throw invalid("it isn't srv settings"); }
  if (!isObject(value) || typeof value.version !== 'number') throw invalid("it isn't srv settings");
  if (value.version !== VERSION) throw invalid("it's from a newer version of srv");
  const [follows, accounts] = [list(value.follows), list(value.accounts)];
  if (follows.length > MAX_FOLLOWS || accounts.length > MAX_ACCOUNTS) throw invalid("there's too much of it");
  return {
    follows: follows.flatMap((f) => {
      const url = webUrl(f.url);
      return url ? [{ url, title: short(f.title), description: short(f.description), link: short(f.link), image: webUrl(f.image) }] : [];
    }),
    host: webUrl(value.host)?.replace(/\/+$/, '') ?? null,
    accounts: accounts.map((a) => {
      const name = typeof a.name === 'string' && nameProblem(a.name) === null ? a.name.trim() : null;
      try {
        const { privateKeyPem, fingerprint } = importKey(String(a.private_key));
        return { name, privateKeyPem, fingerprint };
      } catch {
        throw invalid("one of the accounts has a key that doesn't work");
      }
    }),
  };
}

export const isEmpty = ({ follows, host, accounts }: Contents): boolean => follows.length === 0 && host === null && accounts.length === 0;
