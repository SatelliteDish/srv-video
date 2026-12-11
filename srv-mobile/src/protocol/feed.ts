// The srv feed format: RSS 2.0 plus `srv:` elements. See srv-core/src/feed/FeedFormat.md.
// Feeds are untrusted: callers cap the bytes, and this only ever produces plain data.
import { XMLParser } from 'fast-xml-parser';

import type { Access } from './types';

export const HLS_MIME = 'application/vnd.apple.mpegurl';

export interface VideoSource { url: string; mime: string; dimensions: [number, number] | null }
export interface PostMeta {
  title: string;
  thumbnail: string | null;
  description: string | null;
  tags: string[];
  related: string[];
  references: Record<string, string[]>;
}
export interface VideoPost {
  guid: string | null;
  /** When it was uploaded, in seconds since the Unix epoch. Hosts didn't always say. */
  published: number | null;
  meta: PostMeta;
  commentUrl: string | null;
  ratingUrl: string | null;
  viewsUrl: string | null;
  sources: VideoSource[];
}
export interface OwnerKey { modulus: string; exponent: string }
export interface Feed {
  title: string;
  link: string;
  description: string;
  image: string | null;
  owner: OwnerKey;
  access: Access;
  related: string[];
  videos: VideoPost[];
}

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

/** An element's text, whether it has attributes or not. Empty counts as absent. */
function text(v: unknown): string | null {
  const raw = isNode(v) ? v['#text'] : v;
  return typeof raw === 'string' && raw !== '' ? raw : null;
}

function asNode(v: unknown): Node { return isNode(v) ? v : {}; }
function asList(v: unknown): unknown[] { return Array.isArray(v) ? v : []; }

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

function parseMeta(meta: Node): PostMeta {
  const title = text(meta['srv:Title']);
  if (title === null) throw new FeedError('Missing required field "srv:Title"');
  const references: Record<string, string[]> = Object.create(null);
  for (const r of asList(meta['srv:Reference'])) {
    const refTitle = requiredAttr(r, 'title', 'srv:Reference');
    const url = text(r);
    if (url !== null) (references[refTitle] ??= []).push(url);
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

function urlOf(item: Node, name: string): string | null {
  return item[name] === undefined ? null : requiredAttr(item[name], 'url', name);
}

/** An RSS date. Nothing depends on it, so one that can't be read isn't worth refusing a feed over. */
function parseDate(value: string | null): number | null {
  const ms = value === null ? NaN : Date.parse(value);
  return ms >= 0 ? Math.floor(ms / 1000) : null;
}

function parseItem(item: Node): VideoPost {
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

/** Parses a feed. A malformed item fails the whole feed, as on desktop. */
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
  const key = required(required(channel, 'srv:owner'), 'srv:RSAKeyValue');
  const modulus = text(key['srv:Modulus']);
  const exponent = text(key['srv:Exponent']);
  if (modulus === null || !/^\d+$/.test(modulus)) throw new FeedError('Invalid "srv:Modulus"');
  if (exponent === null || !/^\d+$/.test(exponent)) throw new FeedError('Invalid "srv:Exponent"');
  return {
    title: text(channel.title) ?? '',
    link: text(channel.link) ?? '',
    description: text(channel.description) ?? '',
    image: text(asNode(channel.image).url),
    owner: { modulus, exponent },
    access: parseAccess(channel),
    related: asList(channel['srv:related']).map((r) => requiredAttr(r, 'url', 'srv:related')),
    videos: asList(channel.item).map((i) => parseItem(asNode(i))),
  };
}

export const findVideo = (feed: Feed, guid: string): VideoPost | undefined =>
  feed.videos.find((v) => v.guid === guid);

/** Whether a members-only feed was served with access tokens, i.e. to a member. */
export const hasAccessTokens = (feed: Feed): boolean =>
  feed.videos.some((v) => v.sources.some((s) => s.url.includes('access=')));
