// Uploading a video, in parts, so an interrupted upload can carry on. A thumbnail follows in its
// own request, once the video exists.
//
// Each part is copied to a small file and sent from there by Expo's uploader, which streams from
// disk. Sending the bytes with fetch instead runs out of heap on Android, whose limit can be under
// 200 MB, as the buffers it copies them into pile up.
//
// It runs only while the app is open, and the screen stays awake meanwhile.
import { File, Paths, type FileHandle } from 'expo-file-system';
import { activateKeepAwakeAsync, deactivateKeepAwake } from 'expo-keep-awake';
import { create } from 'zustand';

import type { ApiClient } from '../api/client';
import { ApiError, errorMessage, MAX_IMAGE_BYTES } from '../api/http';
import { friendlyError } from '../api/clients';
import { humanSize } from '../protocol/format';
import type { VideoInfo, VideoMetadata } from '../protocol/types';
import { sendMissingParts, type SendPart } from './parts';

const KEEP_AWAKE = 'srv-upload';

export interface PickedFile { uri: string; name: string; mime: string; size: number }
export interface UploadJob { title: string; feedTitle: string; sent: number; total: number }
export type UploadOutcome =
  | { ok: true; title: string; warning: string | null }
  /** `canCarryOn` means `carryOn` will pick up where it stopped. */
  | { ok: false; message: string; canCarryOn: boolean };

interface UploadArgs { client: ApiClient; slug: string; feedTitle: string; meta: VideoMetadata; video: PickedFile; thumbnail: PickedFile | null }

interface UploadState {
  job: UploadJob | null;
  outcome: UploadOutcome | null;
  carryOn(): Promise<VideoInfo | null>;
  start(args: { client: ApiClient; slug: string; feedTitle: string; meta: VideoMetadata; video: PickedFile; thumbnail: PickedFile | null }): Promise<VideoInfo | null>;
  cancel(): void;
  clearOutcome(): void;
}

let abort: AbortController | null = null;
/** The upload that last stopped partway, to carry on with. */
let interrupted: { args: UploadArgs; id: string } | null = null;

/** The type of an image from its first bytes, as the host will check it. Null if unsupported. */
export function imageType(bytes: Uint8Array): string | null {
  const ascii = (from: number, to: number) => String.fromCharCode(...bytes.slice(from, to));
  if (bytes[0] === 0x89 && ascii(1, 4) === 'PNG') return 'image/png';
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return 'image/jpeg';
  if (ascii(0, 4) === 'RIFF' && ascii(8, 12) === 'WEBP') return 'image/webp';
  return null;
}

/** Reads a picked image, or throws saying what's wrong with it. */
export async function readImage(file: PickedFile, what: string): Promise<Uint8Array> {
  if (file.size > MAX_IMAGE_BYTES) throw new Error(`The ${what} is ${humanSize(file.size)}; the limit is ${humanSize(MAX_IMAGE_BYTES)}.`);
  const bytes = await new File(file.uri).bytes();
  if (bytes.length > MAX_IMAGE_BYTES) throw new Error(`The ${what} is ${humanSize(bytes.length)}; the limit is ${humanSize(MAX_IMAGE_BYTES)}.`);
  if (!imageType(bytes)) throw new Error(`The ${what} must be a PNG, JPEG or WebP image.`);
  return bytes;
}

export const useUpload = create<UploadState>((set, get) => ({
  job: null,
  outcome: null,

  async start(args) {
    if (get().job) return null;
    interrupted = null;
    return run(args, null, set);
  },

  async carryOn() {
    if (get().job || !interrupted) return null;
    const { args, id } = interrupted;
    return run(args, id, set);
  },

  cancel() {
    abort?.abort();
    if (interrupted) {
      void interrupted.args.client.abortUpload(interrupted.id).catch(() => undefined);
      interrupted = null;
      set({ outcome: null });
    }
  },
  clearOutcome() { set({ outcome: null }); },
}));

async function run(args: UploadArgs, resuming: string | null, set: (state: Partial<UploadState>) => void): Promise<VideoInfo | null> {
  const { client, slug, feedTitle, meta, video, thumbnail } = args;
  const controller = new AbortController();
  abort = controller;
  set({ job: { title: meta.title, feedTitle, sent: 0, total: video.size }, outcome: null });
  void activateKeepAwakeAsync(KEEP_AWAKE).catch(() => undefined);
  const handle = new File(video.uri).open();
  let id = resuming;
  try {
    // Check the picture first: the video can take hours, so it shouldn't fail afterwards.
    const image = thumbnail ? await readImage(thumbnail, 'thumbnail') : null;
    const session = resuming ? await client.uploadSession(resuming) : await client.startUpload(slug, meta, video.size);
    id = session.id;
    const info = await sendMissingParts(client, session, {
      signal: controller.signal,
      send: sendFromFile(handle),
      onProgress: (sent, total) => set({ job: { title: meta.title, feedTitle, sent, total } }),
    });
    interrupted = null;

    let warning: string | null = null;
    if (image) {
      try {
        await client.setVideoThumbnail(info.id, image);
      } catch (e) {
        warning = `The thumbnail wasn't added: ${friendlyError(e)} You can add it by editing the video.`;
      }
    }
    set({ outcome: { ok: true, title: meta.title, warning } });
    return info;
  } catch (e) {
    if (controller.signal.aborted) {
      interrupted = null;
      if (id) void client.abortUpload(id).catch(() => undefined);
    } else {
      interrupted = id ? { args, id } : null;
      set({ outcome: { ok: false, message: friendlyError(e), canCarryOn: id !== null } });
    }
    return null;
  } finally {
    handle.close();
    try { partFile().delete(); } catch { /* Never made, or the cache got cleared. */ }
    abort = null;
    set({ job: null });
    void deactivateKeepAwake(KEEP_AWAKE).catch(() => undefined);
  }
}

const partFile = () => new File(Paths.cache, 'srv-upload-part');

/** Sends a part of the file open in `handle`, going through a copy on disk. See the top. */
const sendFromFile = (handle: FileHandle): SendPart => async (url, offset, length, onSent, signal) => {
  handle.offset = offset;
  const bytes = await handle.readBytes(length);
  if (bytes.length !== length) throw new ApiError(400, 'The file changed while it was being uploaded.');
  const file = partFile();
  file.create({ overwrite: true });
  await file.write(bytes);

  // No login goes with it: the URL is the permission, and it can be on another service.
  const task = file.createUploadTask(url, {
    httpMethod: 'PUT',
    onProgress: ({ bytesSent }) => onSent(bytesSent),
  });
  const cancel = () => task.cancel();
  signal?.addEventListener('abort', cancel);
  try {
    // A failure in here is the connection, however the native code words it, so say so.
    const result = await task.uploadAsync().catch(() => {
      throw new TypeError('Network request failed');
    });
    if (result.status < 200 || result.status >= 300) throw new ApiError(result.status, errorMessage(result.status, result.body));
    const header = Object.keys(result.headers).find((name) => name.toLowerCase() === 'etag');
    if (!header) throw new ApiError(400, "This host didn't say it received a part.");
    return result.headers[header];
  } finally {
    signal?.removeEventListener('abort', cancel);
  }
};
