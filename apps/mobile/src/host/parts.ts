// Sending a video in parts, the same way as srv-core's client. How a part gets sent and how long
// to wait are passed in, so this runs in tests as well as on devices.
import { ApiError } from '../api/http';
import type { ApiClient } from '../api/client';
import type { UploadSession, UploadedPart, VideoInfo } from '../protocol/types';

/** How many times to try each part before giving up, waiting longer between each. */
export const MAX_PART_ATTEMPTS = 5;
/** How many part URLs to ask for at once, as they can expire before they're used. */
const URL_BATCH = 16;

/** Sends the bytes of the file from `offset`, `length` long, to `url`, returning the part's etag. */
export type SendPart = (url: string, offset: number, length: number, onSent: (bytes: number) => void, signal?: AbortSignal) => Promise<string>;

export interface SendOptions {
  send: SendPart;
  /** Called with how much has been sent. Never goes backwards. */
  onProgress(sent: number, total: number): void;
  signal?: AbortSignal;
  wait?(ms: number): Promise<void>;
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export const partLength = (session: UploadSession, number: number): number =>
  Math.min(session.part_size, session.size - (number - 1) * session.part_size);

/** Sends whatever hasn't arrived yet of `session`, then finishes it. */
export async function sendMissingParts(client: ApiClient, session: UploadSession, options: SendOptions): Promise<VideoInfo> {
  const { send, onProgress, signal, wait = sleep } = options;
  const parts: UploadedPart[] = [...session.parts];
  let sent = parts.reduce((total, part) => total + partLength(session, part.number), 0);
  let furthest = sent;
  onProgress(furthest, session.size);
  const report = (done: number) => {
    if (done <= furthest) return;
    furthest = done;
    onProgress(furthest, session.size);
  };

  const received = new Set(parts.map((part) => part.number));
  const missing: number[] = [];
  for (let n = 1; n <= session.part_count; n++) if (!received.has(n)) missing.push(n);

  for (let i = 0; i < missing.length; i += URL_BATCH) {
    const { parts: urls } = await client.partUrls(session.id, missing.slice(i, i + URL_BATCH));
    for (const part of urls) {
      signal?.throwIfAborted();
      const length = partLength(session, part.number);
      let url = part.url;
      for (let attempt = 1; ; attempt++) {
        try {
          const offset = (part.number - 1) * session.part_size;
          const etag = await send(client.partTarget(url), offset, length, (bytes) => report(sent + bytes), signal);
          parts.push({ number: part.number, etag });
          break;
        } catch (e) {
          // A request that can't work, or one that was cancelled, won't get better for trying.
          if (signal?.aborted || attempt >= MAX_PART_ATTEMPTS || (e instanceof ApiError && e.status === 400)) throw e;
          await wait(1000 * 2 ** attempt);
          // If this fails too, the old URL gets another go: the connection's the likely problem.
          try { url = (await client.partUrls(session.id, [part.number])).parts[0]?.url ?? url; } catch { /* See above. */ }
        }
      }
      sent += length;
      report(sent);
    }
  }
  return client.completeUpload(session.id, parts);
}

/** Sends parts from memory. Too much for a phone's heap, but fine for tests. See upload.ts. */
export const sendFromMemory = (client: ApiClient, read: (offset: number, length: number) => Promise<Uint8Array>): SendPart =>
  async (url, offset, length, onSent, signal) => {
    const bytes = await read(offset, length);
    if (bytes.length !== length) throw new ApiError(0, 'The file changed while it was being uploaded.');
    const etag = await client.putPart(url, bytes, signal);
    onSent(length);
    return etag;
  };
