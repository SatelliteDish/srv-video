// The srv feed format: RSS 2.0 plus `srv:` elements. See core/src/feed/FeedFormat.md. Ported
// from apps/mobile/src/protocol/feed.ts. Feeds are untrusted: callers cap the bytes, and this only
// ever produces plain data. All of it can be passed from a server component to a client one.
import { XMLParser } from 'fast-xml-parser';

import { type Node, isNode, normalize } from './namespace.js';
import { formatVideoRef, parseVideoRef } from './url.js';

export const HLS_MIME = 'application/vnd.apple.mpegurl';

/** Who can watch. With `teaser`, anyone can see what there is, but only members can watch it. */
export type Access = 'public' | 'private' | 'teaser';

export interface VideoSource {
  url: string;
  mime: string;
  dimensions: [number, number] | null;
}

/** Links mentioned in a video, under one heading. */
export interface Reference {
  title: string;
  urls: string[];
}

export interface VideoMeta {
  title: string;
  thumbnail: string | null;
  /** Plain text, not HTML. */
  description: string | null;
  tags: string[];
  /** Links to videos the creator recommends with this one. */
  related: string[];
  references: Reference[];
}

export interface Video {
  guid: string | null;
  /** When it was uploaded, in seconds since the Unix epoch. Null from hosts that don't say. */
  published: number | null;
  meta: VideoMeta;
  commentUrl: string | null;
  ratingUrl: string | null;
  viewsUrl: string | null;
  /** The first is always the whole video. One with the HLS type comes in several sizes. */
  sources: VideoSource[];
}

export interface Feed {
  title: string;
  link: string;
  /** Plain text, not HTML. */
  description: string;
  image: string | null;
  access: Access;
  /** Feeds the creator recommends. */
  related: string[];
  /** Newest first. */
  videos: Video[];
}

/** What's wrong with something that was meant to be a feed. */
export class FeedError extends Error {}

const parser = new XMLParser({
  ignoreAttributes: false,
  attributeNamePrefix: '@',
  textNodeName: '#text',
  parseTagValue: false,
  parseAttributeValue: false,
  trimValues: true,
});

const asNode = (v: unknown): Node => (isNode(v) ? v : {});
const asList = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

/** An element's text, whether it has attributes or not. Empty counts as absent. */
function text(v: unknown): string | null {
  const raw = isNode(v) ? v['#text'] : v;
  return typeof raw === 'string' && raw !== '' ? raw : null;
}

function attr(node: unknown, name: string): string | null {
  const value = asNode(node)[`@${name}`];
  return typeof value === 'string' ? value : null;
}

const present = <T,>(v: T | null): v is T => v !== null;

const texts = (v: unknown): string[] => asList(v).map(text).filter(present);

/** A source can't be used without its URL and type. A size that doesn't make sense is an unknown one. */
function parseSource(node: unknown): VideoSource | null {
  const url = attr(node, 'url');
  const mime = attr(node, 'mime');
  const width = attr(node, 'width');
  const height = attr(node, 'height');
  if (url === null || mime === null) return null;
  const sized = width !== null && height !== null && /^\d+$/.test(width) && /^\d+$/.test(height);
  return { url, mime, dimensions: sized ? [Number(width), Number(height)] : null };
}

function parseMeta(meta: Node): VideoMeta {
  // A list rather than an object, so that a heading like `__proto__` is only ever data.
  const references: Reference[] = [];
  for (const node of asList(meta['srv:Reference'])) {
    const heading = attr(node, 'title');
    const url = text(node);
    if (heading === null || url === null) continue;
    const group = references.find((r) => r.title === heading);
    if (group) group.urls.push(url);
    else references.push({ title: heading, urls: [url] });
  }
  return {
    title: text(meta['srv:Title']) ?? '',
    thumbnail: text(meta['srv:Thumbnail']),
    description: text(meta['srv:Description']),
    tags: texts(meta['srv:Tag']),
    related: texts(meta['srv:Related']),
    references,
  };
}

/** An RSS date. Nothing depends on it, so one that can't be read isn't worth refusing a feed over. */
function parseDate(value: string | null): number | null {
  const ms = value === null ? NaN : Date.parse(value);
  return ms >= 0 ? Math.floor(ms / 1000) : null;
}

/** Reads what it can, or gives nothing if there's no video to show or nothing to call it. */
function parseItem(item: Node): Video | null {
  const sources = asList(asNode(item['srv:sources'])['srv:source']).map(parseSource).filter(present);
  if (sources.length === 0) return null;
  const meta = parseMeta(asNode(item['srv:Meta']));
  if (meta.title === '') {
    const title = text(item.title);
    if (title === null) return null;
    meta.title = title;
    meta.description ??= text(item.description);
  }
  return {
    guid: text(item.guid),
    published: parseDate(text(item.pubDate)),
    meta,
    commentUrl: attr(item['srv:comments'], 'url'),
    ratingUrl: attr(item['srv:ratings'], 'url'),
    viewsUrl: attr(item['srv:views'], 'url'),
    sources,
  };
}

/** A mode this doesn't know still means it isn't for everyone. */
function parseAccess(channel: Node): Access {
  if (channel['srv:access'] === undefined) return 'public';
  const mode = attr(channel['srv:access'], 'mode')?.trim().toLowerCase();
  return mode === 'public' || mode === 'private' ? mode : 'teaser';
}

/** Parses a feed's XML. Parts of it that can't be used are left out, so one mistake doesn't hide everything else. */
export function parseFeed(xml: string): Feed {
  let doc: Node;
  let declared: boolean;
  try {
    ({ doc, declared } = normalize(asNode(parser.parse(xml))));
  } catch (e) {
    throw new FeedError(`Feed could not be parsed as RSS: ${(e as Error).message}`);
  }
  const rss = doc.rss;
  if (!isNode(rss) || !isNode(rss.channel)) throw new FeedError('Feed could not be parsed as RSS: no <rss><channel>');
  if (!declared) throw new FeedError("This is an RSS feed, but not a srv one: it doesn't declare the srv namespace");
  const channel = rss.channel;
  return {
    title: text(channel.title) ?? '',
    link: text(channel.link) ?? '',
    description: text(channel.description) ?? '',
    image: text(asNode(channel.image).url),
    access: parseAccess(channel),
    related: asList(channel['srv:related']).map((r) => attr(r, 'url')).filter(present),
    videos: asList(channel.item).map((i) => parseItem(asNode(i))).filter(present),
  };
}

export const findVideo = (feed: Feed, guid: string): Video | undefined => feed.videos.find((v) => v.guid === guid);

/** A link to a video, for sharing or opening in a srv app. A video needs a usable id to have one. */
export function videoLink(feedUrl: string, video: Video): string | null {
  const link = formatVideoRef({ feedUrl, guid: video.guid ?? '' });
  return parseVideoRef(link) && link;
}

/** Whether a video is for members, and this copy of the feed wasn't made for one. */
export const isLocked = (access: Access, video: Video): boolean => access !== 'public' && !video.sources.some((s) => /[?&]access=/.test(s.url));
