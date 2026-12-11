import assert from 'node:assert/strict';
import { test } from 'node:test';

import { fetchFeed, LoadError } from '../dist/feed.js';
import { forgetFeed, loadFeed, shareFeed } from '../dist/load.js';
import { channel, feed, item, owner, video } from './feeds.js';

const answering = (body, init) => async () => new Response(body, init);
const problem = async (fetch) => {
  try {
    await fetchFeed('https://h/f.xml', { fetch });
  } catch (e) {
    assert.ok(e instanceof LoadError);
    return e.problem;
  }
  return null;
};

test('loads a feed, passing options on', async () => {
  let seen;
  const fetch = async (url, init) => { seen = [url, init.next]; return new Response(channel(owner + item())); };
  const loaded = await fetchFeed('https://h/f.xml', { fetch, init: { next: { revalidate: 60 } } });
  assert.equal(loaded.videos.length, 1);
  assert.deepEqual(seen, ['https://h/f.xml', { revalidate: 60 }]);
});

test("says what's wrong", async () => {
  assert.equal(await problem(answering('', { status: 401 })), 'members-only');
  assert.equal(await problem(answering('', { status: 403 })), 'members-only');
  assert.equal(await problem(answering('', { status: 404 })), 'not-found');
  assert.equal(await problem(answering('', { status: 503 })), 'error');
  assert.equal(await problem(answering('<html></html>')), 'error');
  assert.equal(await problem(async () => { throw new TypeError('fetch failed'); }), 'error');
});

test('only fetches web addresses', async () => {
  await assert.rejects(fetchFeed('file:///etc/passwd', { fetch: () => assert.fail('it was fetched') }), LoadError);
});

test('stops reading a feed that never ends', async () => {
  let sent = 0;
  const chunk = new Uint8Array(1024 * 1024);
  const body = new ReadableStream({ pull(c) { sent++; c.enqueue(chunk); } });
  assert.equal(await problem(answering(body)), 'error');
  assert.ok(sent < 20, `${sent} MiB were read`);
});

test('components share one copy of a feed, but not a failure', async (t) => {
  let calls = 0;
  let status = 500;
  t.mock.method(globalThis, 'fetch', async () => { calls++; return new Response(channel(owner), { status }); });
  await assert.rejects(loadFeed('https://h/shared.xml'));
  status = 200;
  const [a, b] = await Promise.all([loadFeed('https://h/shared.xml'), loadFeed('https://h/shared.xml')]);
  assert.equal(a, b);
  assert.equal(calls, 2);
  forgetFeed('https://h/shared.xml');
  await loadFeed('https://h/shared.xml');
  assert.equal(calls, 3);
  const given = feed([video('a')]);
  shareFeed('https://h/given.xml', Promise.resolve(given));
  assert.equal(await loadFeed('https://h/given.xml'), given);
  assert.equal(calls, 3);
});
