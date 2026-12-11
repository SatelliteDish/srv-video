// Plain HTTP helpers. Feeds come from anywhere, so a host that hangs or sends far too much
// mustn't hold anything up.
export type Fetch = typeof globalThis.fetch;

export type ApiErrorKind = 'unauthorized' | 'forbidden' | 'not-found' | 'conflict' | 'invalid' | 'server' | 'network';

export class ApiError extends Error {
  readonly kind: ApiErrorKind;
  constructor(readonly status: number, message: string) {
    super(message);
    this.kind = kindOf(status);
  }
}

function kindOf(status: number): ApiErrorKind {
  switch (status) {
    case 0: return 'network';
    case 400: case 413: return 'invalid';
    case 401: return 'unauthorized';
    case 403: return 'forbidden';
    case 404: return 'not-found';
    case 409: return 'conflict';
    default: return 'server';
  }
}

const REASONS: Record<number, string> = {
  400: 'Bad request', 401: 'Unauthorized', 403: 'Forbidden', 404: 'Not found', 409: 'Conflict', 413: 'Too large',
  416: 'Range not satisfiable', 500: 'Internal server error', 502: 'Bad gateway', 503: 'Busy', 504: 'Gateway timeout',
};

/** The body of a successful response. Not every error is JSON, so fall back to the status. */
export async function checked(response: Response): Promise<string> {
  const body = await response.text();
  if (response.ok) return body;
  throw new ApiError(response.status, errorMessage(response.status, body));
}

/** The message for an error response: `{ "error": … }` if it's that, otherwise the status. */
export function errorMessage(status: number, body: string): string {
  try {
    const message = (JSON.parse(body) as { error?: unknown }).error;
    if (typeof message === 'string') return message;
  } catch { /* Not JSON. */ }
  return REASONS[status] ?? `Request failed (${status})`;
}

/**
 * Checks that a srv host is what answered a request for `/api/v1/health` that had no login. It refuses
 * those, as only admins are told about the server, but the way it does shows what it is.
 */
export async function checkIsHost(response: Response): Promise<true> {
  const body = await response.text();
  if (response.status === 401 && errorMessage(401, body) !== REASONS[401]) return true;
  if (response.ok || response.status === 401) throw new ApiError(0, "That address isn't a srv host.");
  throw new ApiError(response.status, errorMessage(response.status, body));
}

/** Empty bodies (204) decode as undefined. */
export function parseJson<T>(body: string): T {
  return (body === '' ? undefined : JSON.parse(body)) as T;
}

export const TIMEOUT_MS = 15_000;
export const MAX_FEED_BYTES = 16 * 1024 * 1024;
export const MAX_IMAGE_BYTES = 4 * 1024 * 1024;
export const MAX_PLAYLIST_BYTES = 64 * 1024;

/**
 * Downloads `url`, which comes from a feed: web URLs only, stopping at `maxBytes` rather than
 * trusting the server, and giving up after `TIMEOUT_MS`.
 */
export async function fetchLimited(fetchImpl: Fetch, url: string, maxBytes: number): Promise<{ response: Response; bytes: Uint8Array }> {
  if (!/^https?:\/\//i.test(url)) throw new ApiError(0, `Not a web address: ${url}`);
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    const response = await fetchImpl(url, { signal: abort.signal });
    const tooLarge = () => new ApiError(413, `The response is larger than ${Math.floor(maxBytes / 1024)} KiB`);
    if (Number(response.headers.get('content-length') ?? 0) > maxBytes) { abort.abort(); throw tooLarge(); }
    const reader = response.body?.getReader();
    if (!reader) {
      const bytes = new Uint8Array(await response.arrayBuffer());
      if (bytes.length > maxBytes) throw tooLarge();
      return { response, bytes };
    }
    const chunks: Uint8Array[] = [];
    let total = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > maxBytes) { abort.abort(); throw tooLarge(); }
      chunks.push(value);
    }
    const bytes = new Uint8Array(total);
    let at = 0;
    for (const c of chunks) { bytes.set(c, at); at += c.length; }
    return { response, bytes };
  } catch (e) {
    if (e instanceof ApiError) throw e;
    throw new ApiError(0, abort.signal.aborted ? 'The host took too long to answer.' : `Couldn't reach the host: ${(e as Error).message}`);
  } finally {
    clearTimeout(timer);
  }
}

export const decodeUtf8 = (bytes: Uint8Array): string => new TextDecoder().decode(bytes);
