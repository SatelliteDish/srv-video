// What another device shows to start a transfer: `srv://transfer?code=…`. It's in the QR code, and opens
// app/(stack)/transfer.tsx. Does the same as core/src/transfer/link.rs.
import { isPrivateHost } from '../protocol/url';

export const DEFAULT_SERVER = 'wss://transfer.srv-video.org';
const PREFIX = 'srv://transfer?';

export interface TransferLink { server: string; session: string; key: Uint8Array }

export class TransferError extends Error {}

export const toBase64 = (bytes: Uint8Array): string => btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(''));
export const fromBase64 = (text: string): Uint8Array => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

/**
 * A link can come from anywhere, so this only goes where one should lead. What's sent is encrypted either
 * way, but plain `ws://` would show others when, and is only any use on your own network.
 */
export function isTransferServer(server: string): boolean {
  const match = /^(wss?):\/\/(\[[0-9a-f:.]+\]|[^\s/?#:@\\]+)(:\d+)?([/?][^\s#\\]*)?$/i.exec(server);
  if (!match) return false;
  const host = match[2].toLowerCase();
  return match[1].toLowerCase() === 'wss' || isPrivateHost(host) || host === 'localhost' || host === '[::1]' || /^127(\.\d{1,3}){3}$/.test(host);
}

/** From the two parts of a link, as the router gives them. */
export function linkFrom(code: string, server: string = DEFAULT_SERVER): TransferLink {
  const [, version, session, key] = /^(\d+)\.([A-Za-z0-9_-]{22})\.([A-Za-z0-9_-]{43})$/.exec(code.trim()) ?? [];
  if (!version) throw new TransferError("That isn't a code for setting up srv.");
  if (version !== '1') throw new TransferError('That code is from a different version of srv. Update both devices.');
  if (!isTransferServer(server)) throw new TransferError("That code uses a server that can't be trusted.");
  return { server, session, key: fromBase64(`${key.replace(/-/g, '+').replace(/_/g, '/')}=`) };
}

/** Reads a whole link, or only the code from one. */
export function parseLink(text: string): TransferLink {
  const link = text.trim();
  if (!link.startsWith(PREFIX)) return linkFrom(link);
  // By hand, as `URL` is incomplete in React Native.
  const query: Record<string, string> = {};
  for (const pair of link.slice(PREFIX.length).split('&')) {
    const at = pair.indexOf('=');
    try { query[pair.slice(0, at)] = decodeURIComponent(pair.slice(at + 1)); } catch { /* Then it's as if it weren't there. */ }
  }
  return linkFrom(query.code ?? '', query.server);
}
