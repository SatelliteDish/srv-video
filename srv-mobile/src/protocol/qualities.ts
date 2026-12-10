// Port of srv-core/src/feed/source.rs and fetch::parse_resolutions.
import { HLS_MIME, type VideoSource } from './feed';

const MAX_RESOLUTIONS = 16;
const MAX_DIMENSION = 16_384;

export interface Quality { label: string; url: string; hls: boolean }

const shortSide = ([w, h]: [number, number]) => Math.min(w, h);

export const isDynamic = (s: VideoSource): boolean => s.mime === HLS_MIME;

export function atDimensions(s: VideoSource, width: number, height: number): string {
  return `${s.url}${s.url.includes('?') ? '&' : '?'}d=${width}x${height}`;
}

/** The sizes in a multivariant playlist, largest first, without malformed entries or repeats. */
export function parseResolutions(playlist: string): [number, number][] {
  const sizes: [number, number][] = [];
  for (const line of playlist.split(/\r?\n/)) {
    if (!line.startsWith('#EXT-X-STREAM-INF:')) continue;
    const attr = line.slice('#EXT-X-STREAM-INF:'.length).split(',').map((a) => a.trim()).find((a) => a.startsWith('RESOLUTION='));
    const m = attr && /^RESOLUTION=(\d+)x(\d+)$/.exec(attr);
    if (!m) continue;
    const [w, h] = [Number(m[1]), Number(m[2])];
    if (w >= 1 && w <= MAX_DIMENSION && h >= 1 && h <= MAX_DIMENSION) sizes.push([w, h]);
  }
  sizes.sort((a, b) => shortSide(b) - shortSide(a));
  const unique = sizes.filter((s, i) => i === 0 || s[0] !== sizes[i - 1][0] || s[1] !== sizes[i - 1][1]);
  return unique.slice(0, MAX_RESOLUTIONS);
}

/** What can be picked: the full video, then anything smaller from the dynamic source. */
export function qualities(sources: VideoSource[], resolutions: [number, number][]): Quality[] {
  const original = sources[0];
  if (!original) return [];
  const label = original.dimensions ? `${shortSide(original.dimensions)}p (original)` : 'Original';
  const out: Quality[] = [{ label, url: original.url, hls: isDynamic(original) }];
  const dynamic = sources.find(isDynamic);
  if (dynamic) {
    const limit = original.dimensions ? shortSide(original.dimensions) : Infinity;
    for (const size of resolutions) {
      if (shortSide(size) < limit) {
        out.push({ label: `${shortSide(size)}p`, url: atDimensions(dynamic, size[0], size[1]), hls: true });
      }
    }
  }
  return out;
}
