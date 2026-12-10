// Recommendations: what to watch next, built on the device from what creators recommend.
// Port of srv-core/src/watch/recommend.rs; see its doc comment and Recommendations.md.
import { parseVideoRef } from '../protocol/links';
import { findVideo, type Feed, type VideoPost } from '../protocol/feed';
import { isWebUrl } from '../protocol/url';
import type { CachedFeed } from './fetch';

const FRESH_PER_CHUNK = 8;
const LEFTOVER_PER_CHUNK = 4;
const CHUNK = FRESH_PER_CHUNK + LEFTOVER_PER_CHUNK;
export const PAGE = 12;
const MAX_FEEDS_PER_LEVEL = 60;
const CONCURRENT_FETCHES = 8;
const FRESH_FOR_SECS = 60 * 60;
const WARM_AGE_SECS = 30 * 60;

export interface Recommendation { feedUrl: string; feed: Feed; post: VideoPost; tier: number }
type Located = { feedUrl: string; feed: Feed; post: VideoPost };
type FeedAt = { url: string; feed: Feed };

/** Small seeded generator: paging must stay stable for a seed. Not used for anything secret. */
export function seededRandom(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function shuffleFrom<T>(items: T[], from: number, random: () => number): void {
  for (let i = items.length - 1; i > from; i--) {
    const j = from + Math.floor(random() * (i - from + 1));
    [items[i], items[j]] = [items[j], items[i]];
  }
}

const keyOf = (feedUrl: string, post: VideoPost) => JSON.stringify([feedUrl, post.guid ?? post.sources[0]?.url ?? '']);
const tagsOf = (post: VideoPost) => new Set(post.meta.tags.map((t) => t.trim().toLowerCase()).filter((t) => t !== ''));

/** The ordering logic, separate from fetching so it can be tested without a network. */
export class Planner {
  private tags: Set<string>;
  private matchAll: boolean;
  private ended = false;
  private seen: Set<string>;
  private explicit: Located[] = [];
  private levels: FeedAt[][];
  private tiers: Recommendation[][] = [];
  private nextChunkAt = 0;
  private random: () => number;

  private constructor(tags: Set<string>, matchAll: boolean, seen: Set<string>, levels: FeedAt[][], seed: number) {
    this.tags = tags; this.matchAll = matchAll; this.seen = seen; this.levels = levels; this.random = seededRandom(seed);
  }

  static forVideo(feedUrl: string, feed: Feed, video: VideoPost, seed: number): Planner {
    return new Planner(tagsOf(video), false, new Set([keyOf(feedUrl, video)]), [[{ url: feedUrl, feed }]], seed);
  }
  static home(seed: number): Planner { return new Planner(new Set(), true, new Set(), [[]], seed); }

  setExplicit(videos: Located[]): void { this.explicit = videos; }
  knownFeeds(): Set<string> { return new Set(this.levels.flat().map((f) => f.url)); }
  levelCount(): number { return this.levels.length; }
  level(k: number): FeedAt[] { return this.levels[k] ?? []; }
  pushLevel(feeds: FeedAt[]): void { if (feeds.length === 0) this.ended = true; this.levels.push(feeds); }
  hasEnded(): boolean { return this.ended; }
  nextTier(): number { return this.nextChunkAt; }

  private matches(post: VideoPost): boolean {
    if (this.matchAll) return true;
    for (const t of tagsOf(post)) if (this.tags.has(t)) return true;
    return false;
  }

  private buildTier(k: number): void {
    const tier: Recommendation[] = [];
    if (k === 0) {
      for (const { feedUrl, feed, post } of this.explicit) {
        const key = keyOf(feedUrl, post);
        if (!this.seen.has(key)) { this.seen.add(key); tier.push({ feedUrl, feed, post, tier: 0 }); }
      }
      shuffleFrom(tier, 0, this.random);
    }
    const firstShuffled = tier.length;
    const candidates: Located[] = [];
    for (const { url, feed } of this.level(k)) {
      for (const post of feed.videos) if (this.matches(post)) candidates.push({ feedUrl: url, feed, post });
    }
    if (k > 0) {
      for (const { url, feed } of this.level(k - 1)) {
        for (const post of feed.videos) if (!this.matches(post)) candidates.push({ feedUrl: url, feed, post });
      }
    }
    for (const { feedUrl, feed, post } of candidates) {
      const key = keyOf(feedUrl, post);
      if (!this.seen.has(key)) { this.seen.add(key); tier.push({ feedUrl, feed, post, tier: k }); }
    }
    shuffleFrom(tier, firstShuffled, this.random);
    this.tiers.push(tier);
  }

  isDone(): boolean {
    return this.ended && this.tiers.length >= this.levels.length && this.tiers.every((t) => t.length === 0);
  }

  nextChunk(): Recommendation[] {
    const k = this.nextChunkAt;
    while (this.tiers.length <= k) this.buildTier(this.tiers.length);
    this.nextChunkAt++;
    const chunk = this.tiers[k].splice(0, Math.min(FRESH_PER_CHUNK, this.tiers[k].length));
    let room = Math.max(CHUNK - chunk.length, LEFTOVER_PER_CHUNK);
    for (let i = 0; i < k && room > 0; i++) {
      const taken = this.tiers[i].splice(0, Math.min(room, this.tiers[i].length));
      chunk.push(...taken);
      room -= taken.length;
    }
    shuffleFrom(chunk, 0, this.random);
    return chunk;
  }
}

export interface FeedProvider {
  cached(url: string): Promise<CachedFeed | null>;
  /** Fetched anonymously: recommendations never sign in. */
  fetch(url: string): Promise<Feed>;
  nowSecs(): number;
  isAuthError(e: unknown): boolean;
}

/** Cached when fresh, otherwise fetched, falling back to a stale copy. Failures aren't retried. */
class FeedSource {
  private failed = new Set<string>();
  constructor(private provider: FeedProvider) {}

  private async get(url: string, maxAge: number): Promise<Feed | null> {
    const cached = await this.provider.cached(url).catch(() => null);
    if (cached && this.provider.nowSecs() - cached.fetchedAt < maxAge) return cached.feed;
    try {
      return await this.provider.fetch(url);
    } catch (e) {
      // Private feeds can't be suggested to people who can't see them.
      return this.provider.isAuthError(e) ? null : cached?.feed ?? null;
    }
  }

  /** Fetches `urls`, a few at a time, keeping the ones that worked, in the given order. */
  async getAll(urls: string[], maxAge: number): Promise<FeedAt[]> {
    const wanted = urls.filter((u) => !this.failed.has(u));
    const got = new Map<string, Feed>();
    let next = 0;
    const worker = async () => {
      while (next < wanted.length) {
        const url = wanted[next++];
        const feed = await this.get(url, maxAge);
        if (feed) got.set(url, feed); else this.failed.add(url);
      }
    };
    await Promise.all(Array.from({ length: Math.min(CONCURRENT_FETCHES, wanted.length) }, worker));
    return wanted.flatMap((url) => { const feed = got.get(url); return feed ? [{ url, feed }] : []; });
  }
}

/** Unique feed URLs, skipping `known`, at most MAX_FEEDS_PER_LEVEL. */
export function newFeeds(urls: Iterable<string>, known: Set<string>): string[] {
  const out: string[] = [];
  for (const url of urls) {
    if (!known.has(url) && !out.includes(url) && isWebUrl(url)) {
      out.push(url);
      if (out.length === MAX_FEEDS_PER_LEVEL) break;
    }
  }
  return out;
}

/** Recommendations page by page. Cheap to create; feeds are fetched as pages need them. */
export class Recommender {
  private source: FeedSource;
  private started = false;

  private constructor(private planner: Planner, private followed: string[], private relatedVideos: string[], provider: FeedProvider) {
    this.source = new FeedSource(provider);
  }

  static forVideo(feedUrl: string, feed: Feed, video: VideoPost, followed: string[], seed: number, provider: FeedProvider): Recommender {
    return new Recommender(Planner.forVideo(feedUrl, feed, video, seed), followed, video.meta.related, provider);
  }
  static home(followed: string[], seed: number, provider: FeedProvider): Recommender {
    return new Recommender(Planner.home(seed), followed, [], provider);
  }

  private async resolveRelated(): Promise<void> {
    const refs = this.relatedVideos.flatMap((r) => { const p = parseVideoRef(r); return p ? [p] : []; });
    const urls = [...new Set(refs.map((r) => r.feedUrl))];
    const feeds = new Map((await this.source.getAll(urls, FRESH_FOR_SECS)).map((f) => [f.url, f.feed]));
    const current = this.planner.level(0)[0];
    if (current) feeds.set(current.url, current.feed);
    this.planner.setExplicit(refs.flatMap((r) => {
      const feed = feeds.get(r.feedUrl);
      const post = feed && findVideo(feed, r.guid);
      return feed && post ? [{ feedUrl: r.feedUrl, feed, post }] : [];
    }));
  }

  private async grow(): Promise<void> {
    const k = this.planner.levelCount();
    const known = this.planner.knownFeeds();
    const related = (level: FeedAt[]) => level.flatMap((f) => f.feed.related);
    const urls = k === 1
      ? newFeeds([...this.followed, ...related(this.planner.level(0))], known)
      : newFeeds(related(this.planner.level(k - 1)), known);
    this.planner.pushLevel(urls.length === 0 ? [] : await this.source.getAll(urls, FRESH_FOR_SECS));
  }

  private async prepare(ahead: number): Promise<void> {
    if (!this.started) { this.started = true; await this.resolveRelated(); }
    const want = this.planner.nextTier() + ahead;
    while (this.planner.levelCount() <= want && !this.planner.hasEnded()) await this.grow();
  }

  /** At least PAGE recommendations while there are any. Empty when everything has been shown. */
  async nextPage(): Promise<Recommendation[]> {
    const page: Recommendation[] = [];
    // Each chunk can come up short; a bounded number of tries keeps a sparse graph from looping.
    for (let i = 0; i < 64 && page.length < PAGE && !this.planner.isDone(); i++) {
      await this.prepare(0);
      page.push(...this.planner.nextChunk());
    }
    return page;
  }

  preload(): Promise<void> { return this.prepare(1); }
  isDone(): boolean { return this.planner.isDone(); }
}

export interface ExploreFeed { url: string; feed: Feed; recommendedBy: number; distance: number }

/** Feeds `frontier` recommends that aren't `known`, most-recommended first. */
export function rankCandidates(frontier: Feed[], known: Set<string>): [string, number][] {
  const counts = new Map<string, number>();
  for (const feed of frontier) {
    for (const url of new Set(feed.related)) {
      if (!known.has(url) && isWebUrl(url)) counts.set(url, (counts.get(url) ?? 0) + 1);
    }
  }
  // Array.prototype.sort is stable, so ties keep the order they were found in.
  return [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, MAX_FEEDS_PER_LEVEL);
}

/** Feeds to explore, outward from the ones you follow. Feeds you follow are never suggested. */
export class Explorer {
  private source: FeedSource;
  private known: Set<string>;
  private frontier: Feed[] = [];
  private queue: ExploreFeed[] = [];
  private distance = 1;
  private started = false;
  private ended = false;

  constructor(private followed: string[], provider: FeedProvider) {
    this.source = new FeedSource(provider);
    this.known = new Set(followed);
  }

  private async grow(): Promise<void> {
    if (!this.started) {
      this.started = true;
      this.frontier = (await this.source.getAll(newFeeds(this.followed, new Set()), FRESH_FOR_SECS)).map((f) => f.feed);
    }
    const ranked = rankCandidates(this.frontier, this.known);
    for (const [url] of ranked) this.known.add(url);
    const counts = new Map(ranked);
    const fetched = await this.source.getAll(ranked.map(([u]) => u), FRESH_FOR_SECS);
    this.distance++;
    this.ended = fetched.length === 0;
    this.frontier = fetched.map((f) => f.feed);
    for (const { url, feed } of fetched) {
      this.queue.push({ url, feed, recommendedBy: counts.get(url) ?? 1, distance: this.distance });
    }
  }

  async nextPage(n: number): Promise<ExploreFeed[]> {
    while (this.queue.length < n && !this.ended) await this.grow();
    return this.queue.splice(0, n);
  }
  isDone(): boolean { return this.ended && this.queue.length === 0; }
}

/** Refreshes cached copies of followed feeds and what they recommend, so pages are quick. */
export async function warm(followed: string[], provider: FeedProvider): Promise<void> {
  const source = new FeedSource(provider);
  const first = await source.getAll(newFeeds(followed, new Set()), WARM_AGE_SECS);
  const second = newFeeds(first.flatMap((f) => f.feed.related), new Set(first.map((f) => f.url)));
  await source.getAll(second, WARM_AGE_SECS);
}
