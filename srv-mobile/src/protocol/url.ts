// URL rules shared with srv-core. Hand-written rather than using `URL`, which is incomplete
// in React Native, and so the same code runs in tests and on devices.
const DEFAULT_PORTS: Record<string, string> = { http: '80', https: '443' };

/** An `http://` or `https://` URL with something after the scheme and no spaces. */
export function isWebUrl(url: string): boolean {
  const rest = url.startsWith('https://') ? url.slice(8) : url.startsWith('http://') ? url.slice(7) : null;
  return rest !== null && rest !== '' && !rest.startsWith('/') && !/[\s\\]/.test(rest);
}

/** The `host[:port]` part of a URL, lowercased. Logins are bound to it. */
export function authorityOf(url: string): string {
  const scheme = url.indexOf('://');
  const rest = scheme === -1 ? url : url.slice(scheme + 3);
  const end = rest.search(/[/?#]/);
  const authority = end === -1 ? rest : rest.slice(0, end);
  return authority.slice(authority.lastIndexOf('@') + 1).toLowerCase();
}

/** What logins and signatures are bound to: `authorityOf` plus any path the host is under. */
export function audienceOf(baseUrl: string): string {
  const scheme = baseUrl.indexOf('://');
  const rest = (scheme === -1 ? baseUrl : baseUrl.slice(scheme + 3)).split(/[?#]/)[0];
  const slash = rest.indexOf('/');
  const path = slash === -1 ? '' : rest.slice(slash).replace(/\/+$/, '');
  return authorityOf(baseUrl) + path.toLowerCase();
}

/** The path of a web URL, without its query or fragment. */
function pathOf(url: string): string {
  const rest = url.trim().replace(/^https?:\/\//i, '').split(/[?#]/)[0];
  const slash = rest.indexOf('/');
  return slash === -1 ? '' : rest.slice(slash);
}

/** Whether a path has anything a URL parser would resolve, so it isn't what it looks like. */
const hasDotSegments = (path: string): boolean => /\\|(^|\/)(\.|%2e){1,2}(\/|$)/i.test(path);

/** The base URL a host's own settings name: its origin plus any path, with no trailing slash. */
export function baseOf(url: string): string | null {
  const origin = originOf(url);
  const path = pathOf(url);
  return origin && (hasDotSegments(path) ? origin : origin + path.replace(/\/+$/, ''));
}

/**
 * The base URL of the host serving a feed or API URL, found from the routes every host serves
 * under its base. Comes from the URL alone, as signing in to a private feed has to happen before
 * the feed can be read.
 */
export function hostBaseOf(url: string): string | null {
  const origin = originOf(url);
  if (!origin) return null;
  const path = pathOf(url);
  if (hasDotSegments(path)) return origin;
  const api = path.lastIndexOf('/api/v1/');
  const end = api !== -1 ? api : path.lastIndexOf('/feeds/');
  return origin + (end === -1 ? '' : path.slice(0, end));
}

export interface Origin { scheme: 'http' | 'https'; host: string; port: string | null }

/** Splits a web URL's origin, or null if it isn't one. The host keeps any IPv6 brackets. */
export function parseOrigin(url: string): Origin | null {
  const match = /^(https?):\/\//i.exec(url.trim());
  if (!match) return null;
  const scheme = match[1].toLowerCase() as Origin['scheme'];
  // Bearer tokens depend on this agreeing with whatever really makes the request, and other parsers
  // end the host at a backslash, or drop control characters. Nothing legitimate has any of these,
  // or a login in the URL.
  const rest = url.trim().slice(match[0].length);
  if (/[\s\\\u0000-\u001f\u007f]/.test(rest) || /^[^/?#]*@/.test(rest)) return null;
  const authority = authorityOf(url.trim());
  const parts = /^(\[[0-9a-f:.]+\]|[^:[\]]+)(?::(\d+))?$/.exec(authority);
  if (!parts) return null;
  const port = parts[2] && parts[2] !== DEFAULT_PORTS[scheme] ? String(Number(parts[2])) : null;
  return { scheme, host: parts[1], port };
}

/** `scheme://host[:port]`, without a default port, as reqwest's `Url::origin` gives it. */
export function originOf(url: string): string | null {
  const o = parseOrigin(url);
  return o && `${o.scheme}://${o.host}${o.port ? `:${o.port}` : ''}`;
}

/** Adds the `https://` people leave off when pasting. */
export function withScheme(input: string): string {
  const url = input.trim();
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(url) ? url : `https://${url}`;
}

/** Whether `url` is at `base`: the same origin and on a path boundary. Guards bearer tokens. */
export function isOnHost(url: string, base: string): boolean {
  const origin = originOf(url);
  const path = pathOf(url);
  if (!origin || hasDotSegments(path)) return false;
  const target = origin + path;
  if (!target.startsWith(base)) return false;
  const rest = target.slice(base.length);
  return rest === '' || rest.startsWith('/');
}

function isPrivateIpv4(host: string): boolean {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (!m) return false;
  const [a, b, c, d] = m.slice(1).map(Number);
  if ([a, b, c, d].some((n) => n > 255)) return false;
  return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254);
}

function isPrivateIpv6(host: string): boolean {
  if (!host.startsWith('[') || !host.endsWith(']')) return false;
  const first = parseInt(host.slice(1, -1).split(':')[0] || '0', 16);
  return (first & 0xfe00) === 0xfc00 || (first & 0xffc0) === 0xfe80; // fc00::/7, fe80::/10
}

/** RFC 1918, link-local, unique-local or `.local`: on this network, not the public internet. */
export function isPrivateHost(host: string): boolean {
  const h = host.toLowerCase();
  return h.endsWith('.local') || isPrivateIpv4(h) || isPrivateIpv6(h);
}

export type SignInPolicy =
  | { kind: 'allowed' }
  /** Plain HTTP on this network: tokens can be read by others on it, so ask first. */
  | { kind: 'warn'; authority: string }
  | { kind: 'refused'; reason: string };

/** Whether an account may sign in to the host at `url`. See the HTTP policy in the README. */
export function signInPolicy(url: string, devBuild: boolean): SignInPolicy {
  const origin = parseOrigin(url);
  if (!origin) return { kind: 'refused', reason: `That isn't a web address: ${url}` };
  if (origin.scheme === 'https' || devBuild) return { kind: 'allowed' };
  if (isPrivateHost(origin.host)) return { kind: 'warn', authority: authorityOf(url) };
  return { kind: 'refused', reason: 'Signing in to a public host needs https://. Put the host behind a TLS proxy.' };
}
