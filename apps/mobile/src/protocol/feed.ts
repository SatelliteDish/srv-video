// The srv feed format: RSS 2.0 plus `srv:` elements. See core/src/feed/FeedFormat.md.
// Feeds are untrusted: callers cap the bytes, and this only ever produces plain data.
import { XMLParser } from 'fast-xml-parser';

import { type Node, isNode, normalize } from './namespace';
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
  /** The account behind the feed, if it says. */
  owner: OwnerKey | null;
  access: Access;
  related: string[];
  videos: VideoPost[];
}

export class FeedError extends Error {}

const parser = new XMLParser({
  ignoreAttributes: false,
  attributeNamePrefix: '@',
  textNodeName: '#text',
  parseTagValue: false,
  parseAttributeValue: false,
  trimValues: true,
});


/** An element's text, whether it has attributes or not. Empty counts as absent. */
function text(v: unknown): string | null {
  const raw = isNode(v) ? v['#text'] : v;
  return typeof raw === 'string' && raw !== '' ? raw : null;
}

function asNode(v: unknown): Node { return isNode(v) ? v : {}; }
function asList(v: unknown): unknown[] { return Array.isArray(v) ? v : []; }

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

function parseMeta(meta: Node): PostMeta {
  const references: Record<string, string[]> = Object.create(null);
  for (const r of asList(meta['srv:Reference'])) {
    const refTitle = attr(r, 'title');
    const url = text(r);
    if (refTitle !== null && url !== null) (references[refTitle] ??= []).push(url);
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
function parseItem(item: Node): VideoPost | null {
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

function parseOwner(channel: Node): OwnerKey | null {
  const key = asNode(asNode(channel['srv:owner'])['srv:RSAKeyValue']);
  const modulus = text(key['srv:Modulus']);
  const exponent = text(key['srv:Exponent']);
  return modulus !== null && exponent !== null && /^\d+$/.test(modulus) && /^\d+$/.test(exponent) ? { modulus, exponent } : null;
}

/** Parses a feed. Parts of it that can't be used are left out, so one mistake doesn't hide everything else. */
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
    owner: parseOwner(channel),
    access: parseAccess(channel),
    related: asList(channel['srv:related']).map((r) => attr(r, 'url')).filter(present),
    videos: asList(channel.item).map((i) => parseItem(asNode(i))).filter(present),
  };
}

export const findVideo = (feed: Feed, guid: string): VideoPost | undefined =>
  feed.videos.find((v) => v.guid === guid);

/** Whether a members-only feed was served with access tokens, i.e. to a member. */
export const hasAccessTokens = (feed: Feed): boolean =>
  feed.videos.some((v) => v.sources.some((s) => s.url.includes('access=')));
