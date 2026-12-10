// Saving videos for offline viewing, in the app's own sandbox. They're copies to watch, and
// are never served. File names never come from the feed: the name is a hash plus an extension
// from a short allowlist, so a hostile MIME type can't escape the folder.
import { Directory, File, Paths } from 'expo-file-system';
import * as LegacyFS from 'expo-file-system/legacy';
import { create } from 'zustand';

import { db } from '../db';
import { sha256Hex } from '../crypto';
import { formatVideoRef } from '../protocol/links';
import { HLS_MIME, type Feed, type VideoPost } from '../protocol/feed';
import { isWebUrl } from '../protocol/url';
import { loadImage } from './images';

export interface Download {
  id: string; feedUrl: string; guid: string | null; title: string; feedTitle: string;
  file: string; thumbnail: string | null; size: number; createdAt: number;
}
export interface ActiveDownload { id: string; title: string; feedTitle: string; received: number; total: number }

const extension = (mime: string) => ({ 'video/mp4': 'mp4', 'video/webm': 'webm', 'video/x-matroska': 'mkv', 'video/quicktime': 'mov' } as Record<string, string>)[mime] ?? 'video';

const dir = () => {
  const d = new Directory(Paths.document, 'downloads');
  if (!d.exists) d.create({ intermediates: true });
  return d;
};

/** The first non-dynamic source: scaled versions are many pieces, and only exist on demand. */
export const masterSource = (post: VideoPost) => post.sources.find((s) => s.mime !== HLS_MIME) ?? null;

export function downloadId(feedUrl: string, post: VideoPost): string {
  // Without a guid, use the URL minus its query, as access tokens change.
  const part = post.guid ?? masterSource(post)?.url.split('?')[0] ?? '';
  return sha256Hex(`${feedUrl}\n${part}`).slice(0, 32);
}

interface Row {
  id: string; feed_url: string; guid: string | null; title: string; feed_title: string;
  file: string; thumbnail: string | null; size: number; created_at: number;
}
const toDownload = (r: Row): Download => ({
  id: r.id, feedUrl: r.feed_url, guid: r.guid, title: r.title, feedTitle: r.feed_title,
  file: new File(dir(), r.file).uri, thumbnail: r.thumbnail, size: r.size, createdAt: r.created_at,
});
const loadAll = (): Download[] => db().getAllSync<Row>('SELECT * FROM downloads ORDER BY created_at DESC').map(toDownload);

const tasks = new Map<string, LegacyFS.DownloadResumable>();

interface DownloadsState {
  downloads: Download[];
  active: Record<string, ActiveDownload>;
  errors: Record<string, string>;
  load(): void;
  start(feedUrl: string, feed: Feed, post: VideoPost): Promise<void>;
  cancel(id: string): Promise<void>;
  remove(id: string): void;
  clearError(id: string): void;
}

export const useDownloads = create<DownloadsState>((set, get) => ({
  downloads: [],
  active: {},
  errors: {},

  load() {
    // Anything half-written is from a run that ended mid-download.
    for (const entry of dir().list()) if (entry.name.endsWith('.part')) entry.delete();
    set({ downloads: loadAll() });
  },

  async start(feedUrl, feed, post) {
    const source = masterSource(post);
    const id = downloadId(feedUrl, post);
    if (!source || !isWebUrl(source.url) || get().active[id]) return;
    const name = `${id}.${extension(source.mime)}`;
    const part = new File(dir(), `${name}.part`);
    const title = post.meta.title;
    const setActive = (received: number, total: number) =>
      set((s) => ({ active: { ...s.active, [id]: { id, title, feedTitle: feed.title, received, total } } }));
    const clear = () => { tasks.delete(id); set((s) => { const { [id]: _, ...rest } = s.active; return { active: rest }; }); };

    set((s) => { const { [id]: _, ...rest } = s.errors; return { errors: rest }; });
    setActive(0, 0);
    const task = LegacyFS.createDownloadResumable(source.url, part.uri, {}, (p) => setActive(p.totalBytesWritten, p.totalBytesExpectedToWrite));
    tasks.set(id, task);
    try {
      const result = await task.downloadAsync();
      if (!result) { clear(); return; } // Cancelled.
      const headers = Object.fromEntries(Object.entries(result.headers).map(([k, v]) => [k.toLowerCase(), v]));
      const type = (headers['content-type'] ?? '').split(';')[0].trim().toLowerCase();
      // An error page mustn't be saved as a video.
      if (result.status < 200 || result.status >= 300) throw new Error(`The host answered ${result.status}.`);
      if (!type.startsWith('video/') && type !== 'application/octet-stream') throw new Error("The host didn't send a video.");
      const expected = Number(headers['content-length'] ?? 0);
      if (expected > 0 && part.size !== expected) throw new Error('The download ended early.');
      const finished = new File(dir(), name);
      if (finished.exists) finished.delete();
      part.move(finished);
      // Best-effort: failing to fetch a thumbnail doesn't fail a finished download.
      const thumbnail = post.meta.thumbnail ? await loadImage(post.meta.thumbnail) : null;
      let keptThumbnail: string | null = null;
      if (thumbnail) {
        const copy = new File(dir(), `${id}.thumb`);
        if (copy.exists) copy.delete();
        new File(thumbnail).copy(copy);
        keptThumbnail = copy.uri;
      }
      db().runSync(
        `INSERT INTO downloads (id, feed_url, guid, title, feed_title, file, thumbnail, size, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET title = excluded.title, feed_title = excluded.feed_title, file = excluded.file, thumbnail = excluded.thumbnail, size = excluded.size, created_at = excluded.created_at`,
        id, feedUrl, post.guid, title, feed.title, name, keptThumbnail, finished.size, Math.floor(Date.now() / 1000),
      );
      clear();
      set({ downloads: loadAll() });
    } catch (e) {
      if (part.exists) part.delete();
      clear();
      set((s) => ({ errors: { ...s.errors, [id]: e instanceof Error ? e.message : String(e) } }));
    }
  },

  async cancel(id) {
    const task = tasks.get(id);
    if (!task) return;
    tasks.delete(id);
    await task.cancelAsync().catch(() => undefined);
    for (const entry of dir().list()) if (entry.name.startsWith(`${id}.`) && entry.name.endsWith('.part')) entry.delete();
    set((s) => { const { [id]: _, ...rest } = s.active; return { active: rest }; });
  },

  remove(id) {
    const row = get().downloads.find((d) => d.id === id);
    if (!row) return;
    for (const entry of dir().list()) if (entry.name.startsWith(`${id}.`)) entry.delete();
    db().runSync('DELETE FROM downloads WHERE id = ?', id);
    set({ downloads: loadAll() });
  },

  clearError(id) { set((s) => { const { [id]: _, ...rest } = s.errors; return { errors: rest }; }); },
}));

export const videoLink = (feedUrl: string, post: VideoPost): string | null =>
  post.guid ? formatVideoRef({ feedUrl, guid: post.guid }) : null;
