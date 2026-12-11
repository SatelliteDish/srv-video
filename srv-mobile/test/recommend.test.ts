// Ported from the tests in srv-core/src/watch/recommend.rs.
import type { Feed, VideoPost } from '../src/protocol/feed';
import { Explorer, newFeeds, Planner, rankCandidates, Recommender, seededRandom, type FeedProvider, type Recommendation } from '../src/watch/recommend';

const post = (guid: string, tags: string[] = []): VideoPost => ({
  guid, published: null, commentUrl: null, ratingUrl: null, viewsUrl: null,
  meta: { title: guid, thumbnail: null, description: null, tags, related: [], references: {} },
  sources: [{ url: `https://x/${guid}`, mime: 'video/mp4', dimensions: null }],
});
const feed = (videos: VideoPost[], related: string[] = []): Feed => ({
  title: 'f', link: '', description: '', image: null, owner: { modulus: '1', exponent: '3' }, access: 'public', related, videos,
});
const ids = (chunk: Recommendation[]) => new Set(chunk.map((r) => r.post.guid!));

function planner(seed: number): Planner {
  const current = post('a0', ['Cats']);
  const p = Planner.forVideo('a', feed([current, post('a1', ['cats']), post('a2', ['dogs'])]), current, seed);
  const b = feed([post('b1', ['cats', 'x']), post('b2', ['dogs'])]);
  p.setExplicit([{ feedUrl: 'b', feed: b, post: post('b2', ['dogs']) }]);
  p.pushLevel([{ url: 'b', feed: b }]);
  p.pushLevel([{ url: 'c', feed: feed([post('c1', ['CATS']), post('c2')]) }]);
  p.pushLevel([]);
  return p;
}

test('tiers follow distance and tags', () => {
  const p = planner(1);
  expect(ids(p.nextChunk())).toEqual(new Set(['b2', 'a1']));
  expect(ids(p.nextChunk())).toEqual(new Set(['b1', 'a2']));
  expect(ids(p.nextChunk())).toEqual(new Set(['c1']));
  expect(ids(p.nextChunk())).toEqual(new Set(['c2']));
  expect(p.nextChunk()).toEqual([]);
  expect(p.isDone()).toBe(true);
});

test("big tiers don't block later ones", () => {
  const current = post('cur', ['t']);
  const many = Array.from({ length: 30 }, (_, i) => post(`a${i}`, ['t']));
  const p = Planner.forVideo('a', feed([current, ...many]), current, 7);
  p.pushLevel([{ url: 'b', feed: feed([post('b1', ['t']), post('b2', ['t'])]) }]);
  p.pushLevel([]);
  const first = p.nextChunk();
  expect(first.length).toBe(8);
  const second = ids(p.nextChunk());
  expect(second.has('b1') && second.has('b2')).toBe(true);
  expect(second.size).toBe(12);
  const all = new Set([...ids(first), ...second]);
  while (!p.isDone()) for (const id of ids(p.nextChunk())) { expect(all.has(id)).toBe(false); all.add(id); }
  expect(all.size).toBe(32);
});

test("the creator's picks come first", () => {
  const current = post('cur', ['t']);
  const many = Array.from({ length: 40 }, (_, i) => post(`a${i}`, ['t']));
  for (let seed = 0; seed < 10; seed++) {
    const p = Planner.forVideo('a', feed([current, ...many]), current, seed);
    const other = feed([post('pick1'), post('pick2')]);
    p.setExplicit([{ feedUrl: 'o', feed: other, post: post('pick1') }, { feedUrl: 'o', feed: other, post: post('pick2') }]);
    const first = ids(p.nextChunk());
    expect(first.has('pick1') && first.has('pick2')).toBe(true);
  }
});

test('order is random but stable for a seed', () => {
  const order = (seed: number) => {
    const p = planner(seed);
    const out: string[] = [];
    while (!p.isDone()) out.push(...p.nextChunk().map((r) => r.post.guid!));
    return out;
  };
  expect(order(3)).toEqual(order(3));
  expect(Array.from({ length: 20 }, (_, s) => order(s).join()).some((o) => o !== order(3).join())).toBe(true);
});

test('home pages go outward from what you follow', () => {
  const p = Planner.home(1);
  p.pushLevel([{ url: 'b', feed: feed([post('b1', ['x']), post('b2')]) }]);
  p.pushLevel([{ url: 'c', feed: feed([post('c1')]) }]);
  p.pushLevel([]);
  const tiers: [number, string][] = [];
  while (!p.isDone()) for (const r of p.nextChunk()) tiers.push([r.tier, r.post.guid!]);
  tiers.sort((a, b) => a[0] - b[0] || a[1].localeCompare(b[1]));
  expect(tiers).toEqual([[1, 'b1'], [1, 'b2'], [2, 'c1']]);
});

test('explore ranks the most recommended first', () => {
  const frontier = [
    feed([], ['https://x/1.xml', 'https://x/2.xml', 'https://x/2.xml']),
    feed([], ['https://x/2.xml', 'https://x/followed.xml', 'not a url']),
  ];
  expect(rankCandidates(frontier, new Set(['https://x/followed.xml']))).toEqual([['https://x/2.xml', 2], ['https://x/1.xml', 1]]);
});

test('newFeeds skips known, duplicates and non-web', () => {
  expect(newFeeds(['https://a/f.xml', 'https://b/f.xml', 'https://b/f.xml', 'youtube.com/x', 'http://c/f.xml'], new Set(['https://a/f.xml']))).toEqual(['https://b/f.xml', 'http://c/f.xml']);
});

test('the generator is seeded and in range', () => {
  const a = seededRandom(5); const b = seededRandom(5);
  for (let i = 0; i < 100; i++) { const x = a(); expect(x).toBe(b()); expect(x).toBeGreaterThanOrEqual(0); expect(x).toBeLessThan(1); }
});

function provider(feeds: Record<string, Feed>, cached: Record<string, { fetchedAt: number; feed: Feed }> = {}, log: string[] = []): FeedProvider {
  return {
    nowSecs: () => 10_000,
    cached: async (url) => cached[url] ?? null,
    fetch: async (url) => { log.push(url); if (feeds[url]) return feeds[url]; throw new Error(url === 'https://x/private.xml' ? 'auth' : 'down'); },
    isAuthError: (e) => (e as Error).message === 'auth',
  };
}

describe('fetching', () => {
  test('home walks followed feeds, then what they recommend', async () => {
    const r = Recommender.home(['https://x/a.xml'], 1, provider({
      'https://x/a.xml': feed([post('a1')], ['https://x/b.xml']),
      'https://x/b.xml': feed([post('b1')]),
    }));
    const seen = new Set<string>();
    while (!r.isDone()) { const page = await r.nextPage(); for (const x of page) seen.add(x.post.guid!); if (!page.length) break; }
    expect(seen).toEqual(new Set(['a1', 'b1']));
  });

  test('uses fresh cache, refetches stale, falls back on failure, drops private', async () => {
    const log: string[] = [];
    const r = Recommender.home(['https://x/fresh.xml', 'https://x/stale.xml', 'https://x/down.xml', 'https://x/private.xml'], 1, provider(
      { 'https://x/stale.xml': feed([post('newer')]) },
      {
        'https://x/fresh.xml': { fetchedAt: 10_000 - 60, feed: feed([post('fresh')]) },
        'https://x/stale.xml': { fetchedAt: 0, feed: feed([post('older')]) },
        'https://x/down.xml': { fetchedAt: 0, feed: feed([post('kept')]) },
        'https://x/private.xml': { fetchedAt: 0, feed: feed([post('secret')]) },
      }, log));
    const page = await r.nextPage();
    expect(ids(page)).toEqual(new Set(['fresh', 'newer', 'kept']));
    expect(log).not.toContain('https://x/fresh.xml');
  });

  test('a video page resolves the creator\'s related videos', async () => {
    const cur = { ...post('cur'), meta: { ...post('cur').meta, related: ['https://x/o.xml#pick', 'garbage', 'https://x/o.xml#missing'] } };
    const r = Recommender.forVideo('https://x/a.xml', feed([cur]), cur, [], 1, provider({ 'https://x/o.xml': feed([post('pick')]) }));
    expect((await r.nextPage()).map((x) => x.post.guid)).toEqual(['pick']);
  });

  test('explorer pages outward and never suggests what you follow', async () => {
    const e = new Explorer(['https://x/a.xml'], provider({
      'https://x/a.xml': feed([], ['https://x/b.xml', 'https://x/a.xml']),
      'https://x/b.xml': feed([], ['https://x/c.xml']),
      'https://x/c.xml': feed([]),
    }));
    const page = await e.nextPage(8);
    expect(page.map((f) => [f.url, f.distance])).toEqual([['https://x/b.xml', 2], ['https://x/c.xml', 3]]);
    expect(e.isDone()).toBe(true);
  });
});
