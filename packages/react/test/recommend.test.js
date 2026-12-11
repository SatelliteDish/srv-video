import assert from 'node:assert/strict';
import { test } from 'node:test';

import { byCategory, following, newest, smart } from '../dist/feed.js';
import { findCandidates } from '../dist/recommend.js';
import { feed, video } from './feeds.js';

const FEED = 'https://h/cats.xml';
const at = (v, feedUrl = FEED) => ({ video: v, feedUrl, access: 'public' });
const order = (algorithm, current, videos) => algorithm(at(current), videos.map((v) => ({ ...at(v), suggested: false }))).map((s) => s.video.guid).join(' ');

test('newest goes by date, then by the order in the feed', () => {
  assert.equal(order(newest, video('x', 5), [video('a', 1), video('b', 9), video('c'), video('d', 4), video('e')]), 'b d a c e');
  assert.equal(order(newest, video('x'), [video('a'), video('b'), video('c')]), 'a b c');
  assert.equal(order(newest, video('x', 1), [video('a', 3), video('b', 3)]), 'a b');
});

test('following carries on through a series, then goes back', () => {
  const all = [video('e', 9), video('d', 7), video('b', 3), video('a', 1), video('undated')];
  assert.equal(order(following, video('c', 5), all), 'd e b a undated');
  assert.equal(order(following, video('c'), all), 'e d b a undated');
});

test('byCategory counts the tags in common', () => {
  const all = [video('none', 9, ['dogs']), video('one', 1, ['Cats ']), video('two', 2, ['garden', 'cats']), video('newer', 3, ['cats'])];
  assert.equal(order(byCategory, video('x', 5, ['cats', 'garden']), all), 'two newer one none');
  assert.equal(order(byCategory, video('x', 5), all), 'none newer two one');
});

test('smart weighs up closeness and tags', () => {
  const current = video('x', 100, ['cats', 'garden']);
  // Scores: 0.97 for the day before, 0.5 + 1 for both tags a month away, 0.09 + 1 for both long ago,
  // 0.97 + 0.5 for one tag the day after.
  const all = [video('near', 99), video('month', 130, ['cats', 'garden']), video('old', 400, ['cats', 'garden']), video('nearAndOne', 101, ['cats'])];
  assert.equal(order(smart, current, all), 'month nearAndOne old near');
  assert.equal(order(smart, video('x', 100), [video('far', 300), video('close', 90)]), 'close far');
  assert.equal(order(smart, video('x', null, ['cats']), [video('a', 5), video('b', 1, ['cats']), video('c')]), 'b a c');
});

test('algorithms leave their input alone', () => {
  for (const algorithm of [newest, following, byCategory, smart]) {
    const candidates = Object.freeze([video('a', 1), video('b', 9), video('c', 4)].map((v) => ({ ...at(v), suggested: false })));
    assert.equal(algorithm(at(video('x', 3)), candidates).length, 3);
  }
});

test("offers the rest of the current video's feed", async () => {
  const [a, b, c] = [video('a'), video('b'), video('c')];
  const found = await findCandidates(at(b), [], async () => feed([a, b, c]));
  assert.deepEqual(found, [{ ...at(a), suggested: false }, { ...at(c), suggested: false }]);
});

test('adds suggested videos and feeds, without repeats or what could never play', async () => {
  const feeds = {
    [FEED]: feed([video('a'), video('b'), video('c')]),
    'https://o/birds.xml': feed([video('a'), video('z'), video('nothing', 1, [], { sources: [{ url: 'javascript:x', mime: 'video/mp4', dimensions: null }] }), video(null)]),
    'https://o/members.xml': feed([video('m')], { access: 'teaser' }),
  };
  const loads = [];
  const load = async (url) => { loads.push(url); if (!feeds[url]) throw new Error('down'); return feeds[url]; };
  const suggested = [`${FEED}#c`, `${FEED}#b`, 'https://o/birds.xml#z', 'https://o/birds.xml', 'https://o/members.xml', 'https://o/down.xml', 'javascript:alert(1)', 'nonsense'];
  const found = await findCandidates(at(video('b')), suggested, load);
  assert.deepEqual(found.map((s) => [s.feedUrl, s.video.guid, s.suggested]), [
    [FEED, 'a', false],
    [FEED, 'c', true],
    ['https://o/birds.xml', 'z', true],
    // The same id in another feed is another video.
    ['https://o/birds.xml', 'a', true],
  ]);
  assert.deepEqual(loads.sort(), [FEED, 'https://o/birds.xml', 'https://o/down.xml', 'https://o/members.xml'].sort());
});

test("suggestions can't make a page load any number of feeds, or fill up with one", async () => {
  const loads = new Set();
  const many = feed(Array.from({ length: 500 }, (_, i) => video(`v${i}`)));
  const load = async (url) => { loads.add(url); return url === FEED ? feed([]) : many; };
  const found = await findCandidates(at(video('x')), Array.from({ length: 100 }, (_, i) => `https://o/${i}.xml`), load);
  assert.equal(loads.size, 11);
  assert.equal(found.length, 10 * 50);
});
