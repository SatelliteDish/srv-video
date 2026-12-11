import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FeedError, findVideo, isLocked, isWebUrl, parseFeed, parseVideoRef, videoLink } from '../dist/feed.js';
import { downloadUrl, parseResolutions, playlistUrl, qualities } from '../dist/qualities.js';
import { channel, item, owner, sources, video } from './feeds.js';

test('reads a whole feed', () => {
  const feed = parseFeed(channel(`<image><url>https://h/i.png</url></image>${owner}<srv:access mode="teaser"/><srv:related url="https://o/a.xml"/>${item(
    '<srv:Title>A clip</srv:Title><srv:Description>Desc</srv:Description><srv:Thumbnail>https://h/t</srv:Thumbnail><srv:Tag>one</srv:Tag><srv:Tag>two</srv:Tag><srv:Related>https://h/y.xml#id</srv:Related><srv:Reference title="Sources">https://a</srv:Reference><srv:Reference title="Sources">https://b</srv:Reference>',
    '<pubDate>Tue, 14 Nov 2023 22:13:20 +0000</pubDate><srv:comments url="https://h/c"/><srv:ratings url="https://h/r"/><srv:views url="https://h/v"/>',
  )}`));
  assert.equal(feed.title, 'Cats & dogs');
  assert.equal(feed.image, 'https://h/i.png');
  assert.equal(feed.access, 'teaser');
  assert.deepEqual(feed.related, ['https://o/a.xml']);
  assert.deepEqual(feed.videos[0], {
    guid: 'g1',
    published: 1_700_000_000,
    meta: { title: 'A clip', thumbnail: 'https://h/t', description: 'Desc', tags: ['one', 'two'], related: ['https://h/y.xml#id'], references: [{ title: 'Sources', urls: ['https://a', 'https://b'] }] },
    commentUrl: 'https://h/c',
    ratingUrl: 'https://h/r',
    viewsUrl: 'https://h/v',
    sources: [
      { url: 'https://h/stream/a', mime: 'video/mp4', dimensions: [1920, 1080] },
      { url: 'https://h/stream/a/hls', mime: 'application/vnd.apple.mpegurl', dimensions: null },
    ],
  });
});

test('is plain data all the way down, so a server component can pass it on', () => {
  const feed = parseFeed(channel(`${owner}${item('<srv:Title>t</srv:Title><srv:Reference title="__proto__">https://a</srv:Reference>')}`));
  assert.deepEqual(JSON.parse(JSON.stringify(feed)), feed);
  assert.deepEqual(feed.videos[0].meta.references, [{ title: '__proto__', urls: ['https://a'] }]);
});

test('empty optional elements count as absent, and numbers stay text', () => {
  const { meta } = parseFeed(channel(`${owner}${item('<srv:Title>007</srv:Title><srv:Description/><srv:Tag/><srv:Tag>1e5</srv:Tag><srv:Reference title="S"></srv:Reference>')}`)).videos[0];
  assert.deepEqual(meta, { title: '007', thumbnail: null, description: null, tags: ['1e5'], related: [], references: [] });
});

test("dates that can't be read don't matter", () => {
  for (const date of ['', '<pubDate/>', '<pubDate>whenever</pubDate>', '<pubDate>Mon, 01 Jan 1900 00:00:00 GMT</pubDate>']) {
    assert.equal(parseFeed(channel(`${owner}${item(undefined, date)}`)).videos[0].published, null, date);
  }
});

test("rejects what isn't a srv feed", () => {
  const bad = {
    'no owner': channel(item()),
    'no meta': channel(`${owner}<item><guid>g</guid>${sources}</item>`),
    'no title': channel(`${owner}${item('<srv:Description>d</srv:Description>')}`),
    'no sources': channel(`${owner}<item><srv:Meta><srv:Title>t</srv:Title></srv:Meta></item>`),
    'width only': channel(`${owner}<item><srv:Meta><srv:Title>t</srv:Title></srv:Meta><srv:sources><srv:source url="u" mime="m" width="1"/></srv:sources></item>`),
    'unknown access': channel(`${owner}<srv:access mode="secret"/>`),
    'not RSS': '<html><body>hello</body></html>',
  };
  for (const [name, xml] of Object.entries(bad)) assert.throws(() => parseFeed(xml), FeedError, name);
});

test('finds videos, and knows which are locked', () => {
  const feed = parseFeed(channel(`${owner}${item()}`));
  assert.equal(findVideo(feed, 'g1'), feed.videos[0]);
  assert.equal(findVideo(feed, 'nope'), undefined);
  assert.equal(isLocked('public', feed.videos[0]), false);
  assert.equal(isLocked('teaser', feed.videos[0]), true);
  feed.videos[0].sources[0].url += '?access=token';
  assert.equal(isLocked('teaser', feed.videos[0]), false);
});

test('links to videos', () => {
  assert.deepEqual(parseVideoRef(' https://host.example/feeds/cats.xml#a1B2c3 '), { feedUrl: 'https://host.example/feeds/cats.xml', guid: 'a1B2c3' });
  for (const bad of ['https://youtube.com/watch?v=x', 'ftp://host/feed.xml#a', 'https://host/feed.xml#', '#abc', 'https://#abc', 'https://host/feed.xml#a b']) {
    assert.equal(parseVideoRef(bad), null, bad);
  }
  assert.equal(videoLink('https://h/f.xml', video('a')), 'https://h/f.xml#a');
  for (const guid of [null, '', 'has space']) assert.equal(videoLink('https://h/f.xml', video(guid)), null);
});

test('only web addresses are ever loaded', () => {
  for (const ok of ['https://b/f.xml', 'http://c/f.xml']) assert.ok(isWebUrl(ok), ok);
  for (const bad of ['youtube.com/x', 'https://', 'https:///x', 'https://a b', 'file:///etc/passwd', 'javascript:alert(1)', 'data:text/html,x']) assert.ok(!isWebUrl(bad), bad);
});

test('reads the sizes in a playlist, largest first, without repeats or junk', () => {
  const playlist = '#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1400000,RESOLUTION=854x480\nx\n#EXT-X-STREAM-INF:RESOLUTION=1920x1080,BANDWIDTH=5000000\nx\n#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720\nx\n#EXT-X-STREAM-INF:RESOLUTION=1280x720\nx\n#EXT-X-STREAM-INF:RESOLUTION=abc\nx\n#EXT-X-STREAM-INF:RESOLUTION=99999x1\nx\n';
  assert.deepEqual(parseResolutions(playlist), [[1920, 1080], [1280, 720], [854, 480]]);
});

test('offers the original, then anything smaller, keeping tokens', () => {
  const original = { url: 'https://h/s?access=T', mime: 'video/mp4', dimensions: [1920, 1080] };
  const hls = { url: 'https://h/s/hls?access=T', mime: 'application/vnd.apple.mpegurl', dimensions: null };
  assert.deepEqual(qualities([original, hls], [[1920, 1080], [1280, 720]]), [
    { url: original.url, hls: false, original: true, size: 1080 },
    { url: 'https://h/s/hls?access=T&d=1280x720', hls: true, original: false, size: 720 },
  ]);
  assert.deepEqual(qualities([{ ...original, dimensions: null }, hls], [[640, 360]]).map((q) => q.size), [null, 360]);
  assert.deepEqual(qualities([], []), []);
  assert.equal(playlistUrl([original, hls]), hls.url);
  assert.equal(downloadUrl([hls, original]), 'https://h/s?access=T&download=1');
});

test("sources that aren't web addresses are ignored", () => {
  const bad = [{ url: 'javascript:alert(1)', mime: 'video/mp4', dimensions: null }, { url: 'file:///x', mime: 'application/vnd.apple.mpegurl', dimensions: null }];
  assert.deepEqual([qualities(bad, [[640, 360]]), playlistUrl(bad), downloadUrl(bad)], [[], null, null]);
});
