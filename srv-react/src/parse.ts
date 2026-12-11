// The srv feed format: RSS 2.0 plus `srv:` elements. See srv-core/src/feed/FeedFormat.md. Ported
// from srv-mobile/src/protocol/feed.ts. Feeds are untrusted: callers cap the bytes, and this only
// ever produces plain data. All of it can be passed from a server component to a client one.
import { XMLParser } from 'fast-xml-parser';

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

const REPEATED = new Set(['item', 'srv:related', 'srv:Tag', 'srv:Related', 'srv:Reference', 'srv:source']);

const parser = new XMLParser({
  ignoreAttributes: false,
  attributeNamePrefix: '@',
  textNodeName: '#text',
  parseTagValue: false,
  parseAttributeValue: false,
  trimValues: true,
  isArray: (name) => REPEATED.has(name),
});

type Node = Record<string, unknown>;

const isNode = (v: unknown): v is Node => typeof v === 'object' && v !== null && !Array.isArray(v);
const asNode = (v: unknown): Node => (isNode(v) ? v : {});
const asList = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

/** An element's text, whether it has attributes or not. Empty counts as absent. */
function text(v: unknown): string | null {
  const raw = isNode(v) ? v['#text'] : v;
  return typeof raw === 'string' && raw !== '' ? raw : null;
}

function required(parent: Node, name: string): Node {
  // An empty `<srv:sources/>` parses as '', and still counts as present.
  if (parent[name] === undefined) throw new FeedError(`Missing required field "${name}"`);
  return asNode(parent[name]);
}

function requiredAttr(node: unknown, attr: string, element: string): string {
  const value = asNode(node)[`@${attr}`];
  if (typeof value !== 'string') throw new FeedError(`Missing required field "${attr}" on "${element}"`);
  return value;
}

const texts = (v: unknown): string[] => asList(v).map(text).filter((t): t is string => t !== null);

function parseSource(node: unknown): VideoSource {
  const width = asNode(node)['@width'];
  const height = asNode(node)['@height'];
  if ((width === undefined) !== (height === undefined)) throw new FeedError('A source needs both width and height, or neither');
  let dimensions: [number, number] | null = null;
  if (typeof width === 'string' && typeof height === 'string') {
    if (!/^\d+$/.test(width) || !/^\d+$/.test(height)) throw new FeedError(`Invalid source size "${width}x${height}"`);
    dimensions = [Number(width), Number(height)];
  }
  return { url: requiredAttr(node, 'url', 'srv:source'), mime: requiredAttr(node, 'mime', 'srv:source'), dimensions };
}

function parseMeta(meta: Node): VideoMeta {
  const title = text(meta['srv:Title']);
  if (title === null) throw new FeedError('Missing required field "srv:Title"');
  // A list rather than an object, so that a heading like `__proto__` is only ever data.
  const references: Reference[] = [];
  for (const node of asList(meta['srv:Reference'])) {
    const heading = requiredAttr(node, 'title', 'srv:Reference');
    const url = text(node);
    if (url === null) continue;
    const group = references.find((r) => r.title === heading);
    if (group) group.urls.push(url);
    else references.push({ title: heading, urls: [url] });
  }
  return {
    title,
    thumbnail: text(meta['srv:Thumbnail']),
    description: text(meta['srv:Description']),
    tags: texts(meta['srv:Tag']),
    related: texts(meta['srv:Related']),
    references,
  };
}

const urlOf = (item: Node, name: string): string | null => (item[name] === undefined ? null : requiredAttr(item[name], 'url', name));

/** An RSS date. Nothing depends on it, so one that can't be read isn't worth refusing a feed over. */
function parseDate(value: string | null): number | null {
  const ms = value === null ? NaN : Date.parse(value);
  return ms >= 0 ? Math.floor(ms / 1000) : null;
}

function parseItem(item: Node): Video {
  return {
    guid: text(item.guid),
    published: parseDate(text(item.pubDate)),
    meta: parseMeta(required(item, 'srv:Meta')),
    commentUrl: urlOf(item, 'srv:comments'),
    ratingUrl: urlOf(item, 'srv:ratings'),
    viewsUrl: urlOf(item, 'srv:views'),
    sources: asList(required(item, 'srv:sources')['srv:source']).map(parseSource),
  };
}

function parseAccess(channel: Node): Access {
  if (channel['srv:access'] === undefined) return 'public';
  const mode = requiredAttr(channel['srv:access'], 'mode', 'srv:access').trim().toLowerCase();
  if (mode === 'public' || mode === 'private' || mode === 'teaser') return mode;
  throw new FeedError(`"srv:access" had an unexpected value of "${mode}"`);
}

/** Parses a feed's XML. A malformed video fails the whole feed, as in the other srv clients. */
export function parseFeed(xml: string): Feed {
  let doc: unknown;
  try {
    doc = parser.parse(xml);
  } catch (e) {
    throw new FeedError(`Feed could not be parsed as RSS: ${(e as Error).message}`);
  }
  const rss = asNode(doc).rss;
  if (!isNode(rss) || !isNode(rss.channel)) throw new FeedError('Feed could not be parsed as RSS: no <rss><channel>');
  const channel = rss.channel;
  // Every srv feed names its owner. It isn't used here, but tells one apart from any other RSS.
  required(channel, 'srv:owner');
  return {
    title: text(channel.title) ?? '',
    link: text(channel.link) ?? '',
    description: text(channel.description) ?? '',
    image: text(asNode(channel.image).url),
    access: parseAccess(channel),
    related: asList(channel['srv:related']).map((r) => requiredAttr(r, 'url', 'srv:related')),
    videos: asList(channel.item).map((i) => parseItem(asNode(i))),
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
