// Ported from apps/mobile/src/protocol/qualities.ts.
import { HLS_MIME, type VideoSource } from './parse.js';
import { isWebUrl, withQuery } from './url.js';

const MAX_RESOLUTIONS = 16;
const MAX_DIMENSION = 16_384;

/** A size a video can be played at. */
export interface Quality {
  url: string;
  hls: boolean;
  /** The whole video, exactly as it's kept. */
  original: boolean;
  /** Its shorter side, such as 720. Null for an original that doesn't say. */
  size: number | null;
}

const shortSide = ([w, h]: [number, number]): number => Math.min(w, h);

const isDynamic = (s: VideoSource): boolean => s.mime === HLS_MIME;

/** The link to a video's playlist, which lists the sizes it comes in. */
export const playlistUrl = (sources: VideoSource[]): string | null => sources.find((s) => isDynamic(s) && isWebUrl(s.url))?.url ?? null;

/** The link that saves a video. The host names the file, if it's recent enough to know how. */
export function downloadUrl(sources: VideoSource[]): string | null {
  const whole = sources.find((s) => !isDynamic(s) && isWebUrl(s.url));
  return whole ? withQuery(whole.url, 'download=1') : null;
}

/** The sizes in a playlist, largest first, without malformed entries or repeats. */
export function parseResolutions(playlist: string): [number, number][] {
  const sizes: [number, number][] = [];
  for (const line of playlist.split(/\r?\n/)) {
    if (!line.startsWith('#EXT-X-STREAM-INF:')) continue;
    const m = /[:,]\s*RESOLUTION=(\d+)x(\d+)\s*(?:,|$)/.exec(line);
    if (!m) continue;
    const [w, h] = [Number(m[1]), Number(m[2])];
    if (w >= 1 && w <= MAX_DIMENSION && h >= 1 && h <= MAX_DIMENSION) sizes.push([w, h]);
  }
  sizes.sort((a, b) => shortSide(b) - shortSide(a));
  const unique = sizes.filter((s, i) => s[0] !== sizes[i - 1]?.[0] || s[1] !== sizes[i - 1]?.[1]);
  return unique.slice(0, MAX_RESOLUTIONS);
}

/** What can be picked: the whole video, then anything smaller from the playlist. */
export function qualities(sources: VideoSource[], resolutions: [number, number][]): Quality[] {
  const playable = sources.filter((s) => isWebUrl(s.url));
  const original = playable[0];
  if (!original) return [];
  const limit = original.dimensions ? shortSide(original.dimensions) : null;
  const out: Quality[] = [{ url: original.url, hls: isDynamic(original), original: true, size: limit }];
  const dynamic = playable.find(isDynamic);
  if (dynamic) {
    for (const [w, h] of resolutions) {
      const size = shortSide([w, h]);
      if (limit === null || size < limit) out.push({ url: withQuery(dynamic.url, `d=${w}x${h}`), hls: true, original: false, size });
    }
  }
  return out;
}
