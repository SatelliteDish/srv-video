import crypto from 'node:crypto';

import { FeedError, findVideo, hasAccessTokens, parseFeed } from '../src/protocol/feed';
import { spkiDer, shortFingerprint } from '../src/protocol/ownerKey';
import { parseResolutions, qualities } from '../src/protocol/qualities';

const channel = (inner: string) => `<?xml version="1.0"?><rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0"><channel><title>Cats &amp; dogs</title><link>https://x</link><description>d</description>${inner}</channel></rss>`;
const owner = '<srv:owner><srv:RSAKeyValue><srv:Modulus>2615</srv:Modulus><srv:Exponent>65537</srv:Exponent></srv:RSAKeyValue></srv:owner>';
const sources = '<srv:sources><srv:source url="https://h/stream/a" mime="video/mp4" width="1920" height="1080"/><srv:source url="https://h/stream/a/hls" mime="application/vnd.apple.mpegurl"/></srv:sources>';
const item = (meta = '<srv:Title>A clip</srv:Title>', extra = '') => `<item><title>A clip</title><guid isPermaLink="false">g1</guid><srv:Meta>${meta}</srv:Meta>${extra}${sources}</item>`;

const NS = 'https://srv-video.org/ns/1.0';
const META = '<srv:Meta><srv:Title>A clip</srv:Title></srv:Meta>';
const SOURCES = '<srv:sources><srv:source url="https://h/a.mp4" mime="video/mp4"/></srv:sources>';
const plain = (inner: string) => `<item><title>Plain</title><description>Words</description><guid>g</guid>${inner}</item>`;
const usual = channel(plain(META + SOURCES));
const bare = usual.replace(` xmlns:srv="${NS}"`, '');
const decl = ` xmlns:srv="${NS}"`;

// The same feeds as the tests in core/src/feed/mod.rs, so that every client reads them alike.
const SAME_FEED = {
  'another prefix': usual.replaceAll('srv:', 'v:').replace('xmlns:srv', 'xmlns:v'),
  'declared on the channel': bare.replace('<channel>', `<channel${decl}>`),
  'declared on the item': bare.replace('<item>', `<item${decl}>`),
  'declared on each element': bare.replace('<srv:Meta>', `<srv:Meta${decl}>`).replace('<srv:sources>', `<srv:sources${decl}>`),
  'the default namespace': bare.replace('<srv:Meta>', `<Meta xmlns="${NS}">`).replace('<srv:sources>', `<sources xmlns="${NS}">`).replaceAll('srv:', ''),
  'srv: meaning something else': usual.replaceAll('srv:', 'v:').replace('xmlns:srv', 'xmlns:srv="http://purl.org/dc/elements/1.1/" xmlns:v'),
};
const OTHER = 'xmlns:srv="https://elsewhere.example"';
const NOT_SRV = usual.replace(`xmlns:srv="${NS}"`, OTHER);
const MIXED = channel(plain(`<srv:Meta ${OTHER}><srv:Title>Not this</srv:Title></srv:Meta><srv:Meta><x:Title xmlns:x="https://elsewhere.example">Nor this <b/></x:Title><srv:Title>A clip</srv:Title></srv:Meta>${SOURCES}`));
const SKIPPED = [META, `${META}<srv:sources></srv:sources>`, `${META}<srv:sources><srv:source mime="video/mp4"/></srv:sources>`, ''];

describe('parseFeed', () => {
  test('reads a whole feed', () => {
    const feed = parseFeed(channel(`<image><url>https://h/i.png</url></image>${owner}<srv:access mode="teaser"/><srv:related url="https://o/a.xml"/><srv:related url="https://o/b.xml"/>${item(
      '<srv:Title>A clip</srv:Title><srv:Description>Desc</srv:Description><srv:Thumbnail>https://h/t</srv:Thumbnail><srv:Tag>one</srv:Tag><srv:Tag>two</srv:Tag><srv:Related>https://h/y.xml#id</srv:Related><srv:Reference title="Sources">https://a</srv:Reference><srv:Reference title="Sources">https://b</srv:Reference>',
      '<srv:comments url="https://h/c"/><srv:ratings url="https://h/r"/><srv:views url="https://h/v"/>',
    )}`));
    expect(feed.title).toBe('Cats & dogs');
    expect(feed.image).toBe('https://h/i.png');
    expect(feed.owner).toEqual({ modulus: '2615', exponent: '65537' });
    expect(feed.access).toBe('teaser');
    expect(feed.related).toEqual(['https://o/a.xml', 'https://o/b.xml']);
    const v = feed.videos[0];
    expect(v.guid).toBe('g1');
    expect(v.meta.tags).toEqual(['one', 'two']);
    expect(v.meta.related).toEqual(['https://h/y.xml#id']);
    expect(v.meta.references.Sources).toEqual(['https://a', 'https://b']);
    expect([v.commentUrl, v.ratingUrl, v.viewsUrl]).toEqual(['https://h/c', 'https://h/r', 'https://h/v']);
    expect(v.sources[0]).toEqual({ url: 'https://h/stream/a', mime: 'video/mp4', dimensions: [1920, 1080] });
    expect(v.sources[1].dimensions).toBeNull();
  });

  test.each([
    ['<pubDate>Tue, 14 Nov 2023 22:13:20 +0000</pubDate>', 1_700_000_000],
    ['<pubDate>Wed, 15 Nov 2023 00:13:20 +0200</pubDate>', 1_700_000_000],
    ['<pubDate>whenever</pubDate>', null],
    ['<pubDate/>', null],
    ['', null],
  ])('reads when a video was uploaded: %s', (date, expected) => {
    expect(parseFeed(channel(`${owner}${item(undefined, date)}`)).videos[0].published).toBe(expected);
  });

  test('channel srv:related and Meta srv:Related stay apart', () => {
    const feed = parseFeed(channel(`${owner}<srv:related url="https://feed"/>${item('<srv:Title>t</srv:Title><srv:Related>https://v#1</srv:Related>')}`));
    expect(feed.related).toEqual(['https://feed']);
    expect(feed.videos[0].meta.related).toEqual(['https://v#1']);
  });

  test('empty optional elements count as absent', () => {
    const meta = parseFeed(channel(`${owner}${item('<srv:Title>t</srv:Title><srv:Description/><srv:Thumbnail></srv:Thumbnail><srv:Tag/><srv:Tag>kept</srv:Tag><srv:Related/><srv:Reference title="S"></srv:Reference>')}`)).videos[0].meta;
    expect([meta.description, meta.thumbnail]).toEqual([null, null]);
    expect(meta.tags).toEqual(['kept']);
    expect(meta.related).toEqual([]);
    expect(meta.references).toEqual({});
  });

  test('numeric-looking text stays text', () => {
    const meta = parseFeed(channel(`${owner}${item('<srv:Title>007</srv:Title><srv:Tag>1e5</srv:Tag>')}`)).videos[0].meta;
    expect(meta.title).toBe('007');
    expect(meta.tags).toEqual(['1e5']);
  });

  test('defaults to public, and takes unknown modes to be for members', () => {
    expect(parseFeed(channel(owner)).access).toBe('public');
    for (const access of ['<srv:access mode="secret"/>', '<srv:access/>']) expect(parseFeed(channel(access)).access).toBe('teaser');
  });

  test('finds srv elements by namespace, whatever the prefix', () => {
    const expected = parseFeed(usual);
    expect(expected.videos[0].meta.title).toBe('A clip');
    for (const xml of Object.values(SAME_FEED)) expect(parseFeed(xml)).toEqual(expected);
    expect(parseFeed(MIXED).videos[0].meta.title).toBe('A clip');
  });

  test.each([NOT_SRV, bare, '<html><body>hello</body></html>', ''])("rejects what isn't a srv feed: %s", (xml) => expect(() => parseFeed(xml)).toThrow(FeedError));

  test("one bad video doesn't hide the rest", () => {
    for (const bad of SKIPPED) expect(parseFeed(channel(plain(bad) + plain(META + SOURCES))).videos).toHaveLength(1);
    expect(parseFeed(channel(`<item>${SOURCES}</item>`)).videos).toEqual([]);
  });

  test('makes up for what a video is missing', () => {
    for (const meta of ['', '<srv:Meta></srv:Meta>']) {
      expect(parseFeed(channel(plain(meta + SOURCES))).videos[0].meta).toMatchObject({ title: 'Plain', description: 'Words' });
    }
    const [video] = parseFeed(channel(plain(`${META}<srv:comments/><srv:sources><srv:source url="https://h/x"/><srv:source url="https://h/a" mime="video/mp4" width="1"/></srv:sources>`))).videos;
    expect(video.commentUrl).toBeNull();
    expect(video.sources).toEqual([{ url: 'https://h/a', mime: 'video/mp4', dimensions: null }]);
  });

  test("a channel's mistakes are left out", () => {
    expect(parseFeed(channel('<srv:related/><srv:related url="https://a"/>')).related).toEqual(['https://a']);
    for (const bad of ['', '<srv:owner/>', '<srv:owner><srv:RSAKeyValue><srv:Modulus>abc</srv:Modulus><srv:Exponent>3</srv:Exponent></srv:RSAKeyValue></srv:owner>']) {
      expect(parseFeed(channel(bad)).owner).toBeNull();
    }
  });

  test('a reference titled like an object key is only data', () => {
    const feed = parseFeed(channel(`${owner}${item('<srv:Title>t</srv:Title><srv:Reference title="__proto__">https://a</srv:Reference>')}`));
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
    expect(Object.getOwnPropertyDescriptor(feed.videos[0].meta.references, '__proto__')?.value).toEqual(['https://a']);
  });

  test('finds videos and notices access tokens', () => {
    const feed = parseFeed(channel(`${owner}${item()}`));
    expect(findVideo(feed, 'g1')).toBe(feed.videos[0]);
    expect(findVideo(feed, 'nope')).toBeUndefined();
    expect(hasAccessTokens(feed)).toBe(false);
    feed.videos[0].sources[0].url += '?access=x';
    expect(hasAccessTokens(feed)).toBe(true);
  });
});

describe('qualities, as in source.rs', () => {
  const original = { url: 'https://h/s', mime: 'video/mp4', dimensions: [1920, 1080] as [number, number] };
  const hls = { url: 'https://h/s/hls?access=T', mime: 'application/vnd.apple.mpegurl', dimensions: null };
  test('reads resolutions, largest first, without repeats or junk', () => {
    const playlist = '#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=1400000,RESOLUTION=854x480\nhls?d=854x480\n#EXT-X-STREAM-INF:RESOLUTION=1920x1080,BANDWIDTH=5000000\nx\n#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720\nx\n#EXT-X-STREAM-INF:RESOLUTION=1280x720\nx\n#EXT-X-STREAM-INF:RESOLUTION=abc\nx\n#EXT-X-STREAM-INF:RESOLUTION=99999x1\nx\n';
    expect(parseResolutions(playlist)).toEqual([[1920, 1080], [1280, 720], [854, 480]]);
  });
  test('offers the original then anything smaller, keeping tokens', () => {
    const q = qualities([original, hls], [[1920, 1080], [1280, 720]]);
    expect(q.map((x) => x.label)).toEqual(['1080p (original)', '720p']);
    expect(q[1].url).toBe('https://h/s/hls?access=T&d=1280x720');
    expect(q[0].hls).toBe(false);
    expect(q[1].hls).toBe(true);
  });
  test('no dimensions means "Original" and every size', () => {
    const q = qualities([{ ...original, dimensions: null }, hls], [[640, 360]]);
    expect(q.map((x) => x.label)).toEqual(['Original', '360p']);
  });
  test('no sources, no qualities', () => expect(qualities([], [])).toEqual([]));
});

describe('owner key', () => {
  test('rebuilds the same SPKI DER as a real key', () => {
    const { publicKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
    const jwk = publicKey.export({ format: 'jwk' }) as { n: string; e: string };
    const dec = (b64: string) => BigInt(`0x${Buffer.from(b64, 'base64url').toString('hex')}`).toString();
    expect(Buffer.from(spkiDer(dec(jwk.n), dec(jwk.e))).equals(publicKey.export({ type: 'spki', format: 'der' }) as Buffer)).toBe(true);
  });
  test('short form', () => {
    expect(shortFingerprint('3f2a0000c91d')).toBe('3f2a…c91d');
    expect(shortFingerprint('abcd')).toBe('abcd');
  });
});
