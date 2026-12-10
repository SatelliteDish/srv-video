// Uploading a video, with Expo's uploader: it streams from disk at any size. React Native's own
// FormData doesn't fit videos: on Android part lengths are 32-bit, so 2 GiB and up fails, and on
// iOS the whole body is held in memory. Expo's sends one file per request, so a thumbnail
// follows in its own request, once the video exists.
//
// The server has no resume, so an interrupted upload starts over. It runs only while the app is
// open, and the screen stays awake meanwhile.
import { File, UploadType, type UploadTask } from 'expo-file-system';
import { activateKeepAwakeAsync, deactivateKeepAwake } from 'expo-keep-awake';
import { create } from 'zustand';

import type { ApiClient } from '../api/client';
import { errorMessage, MAX_IMAGE_BYTES, parseJson } from '../api/http';
import { friendlyError } from '../api/clients';
import { humanSize } from '../protocol/format';
import type { VideoInfo, VideoMetadata } from '../protocol/types';

const KEEP_AWAKE = 'srv-upload';

export interface PickedFile { uri: string; name: string; mime: string; size: number }
export interface UploadJob { title: string; feedTitle: string; sent: number; total: number }
export type UploadOutcome =
  | { ok: true; title: string; warning: string | null }
  | { ok: false; message: string };

interface UploadState {
  job: UploadJob | null;
  outcome: UploadOutcome | null;
  start(args: { client: ApiClient; slug: string; feedTitle: string; meta: VideoMetadata; video: PickedFile; thumbnail: PickedFile | null }): Promise<VideoInfo | null>;
  cancel(): void;
  clearOutcome(): void;
}

let task: UploadTask | null = null;
let cancelling = false;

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

  async start({ client, slug, feedTitle, meta, video, thumbnail }) {
    if (get().job) return null;
    cancelling = false;
    set({ job: { title: meta.title, feedTitle, sent: 0, total: video.size }, outcome: null });
    void activateKeepAwakeAsync(KEEP_AWAKE).catch(() => undefined);
    try {
      // Check the picture first: the video can take hours, so it shouldn't fail afterwards.
      const image = thumbnail ? await readImage(thumbnail, 'thumbnail') : null;
      // The server rejects a bad feed before reading the body, which would otherwise look like a
      // reset connection mid-send.
      await client.getFeed(slug);
      // A streamed body can't be retried, so make sure the token is fresh before sending.
      const { token } = await client.currentSession();
      if (cancelling) return null;

      task = new File(video.uri).createUploadTask(client.feedVideosUrl(slug), {
        uploadType: UploadType.MULTIPART,
        fieldName: 'video',
        mimeType: video.mime,
        headers: { authorization: `Bearer ${token}` },
        // Parameters are sent before the file, which is the order the server needs.
        parameters: { meta: JSON.stringify(meta) },
        onProgress: ({ bytesSent, totalBytes }) => {
          // The total includes the multipart framing around the file.
          set((s) => (s.job ? { job: { ...s.job, sent: Math.min(bytesSent, totalBytes), total: totalBytes } } : s));
        },
      });
      const result = await task.uploadAsync();
      if (result.status < 200 || result.status >= 300) throw new Error(errorMessage(result.status, result.body));
      const info = parseJson<VideoInfo>(result.body);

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
      if (!cancelling) set({ outcome: { ok: false, message: friendlyError(e) } });
      return null;
    } finally {
      task = null;
      set({ job: null });
      void deactivateKeepAwake(KEEP_AWAKE).catch(() => undefined);
    }
  },

  cancel() { cancelling = true; task?.cancel(); },
  clearOutcome() { set({ outcome: null }); },
}));
