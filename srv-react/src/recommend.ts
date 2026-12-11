// What to watch next. Everything here works from feeds the page already has or was told about, and
// nothing about the viewer is used or kept.
import { isLocked, videoLink, type Access, type Feed, type Video } from './parse.js';
import { isWebUrl, parseVideoRef } from './url.js';

/** A video, and where it came from: what's needed to play it. */
export interface SelectedVideo {
  video: Video;
  feedUrl: string;
  access: Access;
}

/** A video that could be watched next. */
export interface Suggestion extends SelectedVideo {
  /** Whether it's from `suggested`, rather than only from the current video's feed. */
  suggested: boolean;
}

/** Puts suggestions in order, best first. It can also leave some out. */
export type RecommendationAlgorithm = (current: SelectedVideo, candidates: Suggestion[]) => Suggestion[];

const MAX_FEEDS = 10;
const MAX_PER_FEED = 50;
const SECONDS_PER_DAY = 86_400;
/** How far apart two uploads are when closeness is worth half as much. */
const HALF_DAYS = 30;

/** Sorts by a score, highest first. Ties stay in the order they were in. */
const byScore = (candidates: Suggestion[], score: (s: Suggestion) => number): Suggestion[] =>
  candidates.map((s) => ({ s, score: score(s) })).sort((a, b) => b.score - a.score).map(({ s }) => s);

const tagsOf = ({ video }: SelectedVideo): Set<string> => new Set(video.meta.tags.map((t) => t.trim().toLowerCase()));

function sharedTags(current: Set<string>, other: SelectedVideo): number {
  let shared = 0;
  for (const tag of tagsOf(other)) if (current.has(tag)) shared++;
  return shared;
}

/** The newest upload first. Videos with no date go last, in their feed's order. */
export const newest: RecommendationAlgorithm = (_current, candidates) => byScore(candidates, (s) => s.video.published ?? -1);

/** What was uploaded after the current video, in order, and then what came before it. For a series. */
export const following: RecommendationAlgorithm = (current, candidates) => {
  const now = current.video.published;
  const latest = newest(current, candidates);
  if (now === null) return latest;
  const later = latest.filter((s) => s.video.published !== null && s.video.published > now);
  return [...later.reverse(), ...latest.filter((s) => s.video.published === null || s.video.published <= now)];
};

/** The most tags in common with the current video first, then the newest. */
export const byCategory: RecommendationAlgorithm = (current, candidates) => {
  const tags = tagsOf(current);
  return byScore(newest(current, candidates), (s) => sharedTags(tags, s));
};

/**
 * Weighs up two things: how close together the uploads were, and how many of the current video's
 * tags match. Each is worth up to 1, and being 30 days apart is worth half.
 */
export const smart: RecommendationAlgorithm = (current, candidates) => {
  const tags = tagsOf(current);
  const now = current.video.published;
  return byScore(newest(current, candidates), (s) => {
    const at = s.video.published;
    const closeness = now === null || at === null ? 0 : 1 / (1 + Math.abs(now - at) / SECONDS_PER_DAY / HALF_DAYS);
    return closeness + (tags.size === 0 ? 0 : sharedTags(tags, s) / tags.size);
  });
};

/**
 * Everything that could be watched after `current`: the rest of its feed, and whatever `suggested`
 * links to, which can be videos or whole feeds. Feeds that can't be loaded are left out, and so is
 * anything that couldn't be watched.
 */
export async function findCandidates(current: SelectedVideo, suggested: readonly string[], load: (url: string) => Promise<Feed>): Promise<Suggestion[]> {
  const asked = suggested.map((url) => parseVideoRef(url) ?? { feedUrl: url.trim(), guid: null }).filter((ref) => isWebUrl(ref.feedUrl));
  const feedUrls = [...new Set(asked.map((ref) => ref.feedUrl))].slice(0, MAX_FEEDS);
  const loaded = await Promise.all([...new Set([current.feedUrl, ...feedUrls])].map(async (url) => [url, await load(url).catch(() => null)] as const));
  const feeds = new Map(loaded);

  const found = new Map<string, Suggestion>();
  const add = (feedUrl: string, feed: Feed, videos: Video[], isSuggested: boolean) => {
    for (const video of videos) {
      const link = videoLink(feedUrl, video);
      if (!link || (feedUrl === current.feedUrl && video.guid === current.video.guid)) continue;
      if (isLocked(feed.access, video) || !video.sources.some((s) => isWebUrl(s.url))) continue;
      found.set(link, { video, feedUrl, access: feed.access, suggested: isSuggested || (found.get(link)?.suggested ?? false) });
    }
  };
  const own = feeds.get(current.feedUrl);
  if (own) add(current.feedUrl, own, own.videos, false);
  for (const { feedUrl, guid } of asked) {
    const feed = feeds.get(feedUrl);
    if (feed) add(feedUrl, feed, guid === null ? feed.videos.slice(0, MAX_PER_FEED) : feed.videos.filter((v) => v.guid === guid), true);
  }
  return [...found.values()];
}
