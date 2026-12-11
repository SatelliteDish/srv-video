import type { Fetch } from '../src/api/http';
import { checkLink } from '../src/host/links';
import type { WatchDeps } from '../src/watch/fetch';

const FEED = `<rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0"><channel><title>T</title><srv:owner><srv:RSAKeyValue><srv:Modulus>3</srv:Modulus><srv:Exponent>3</srv:Exponent></srv:RSAKeyValue></srv:owner>
<item><guid>g</guid><srv:Meta><srv:Title>x</srv:Title></srv:Meta><srv:sources><srv:source url="https://h/a" mime="video/mp4"/></srv:sources></item></channel></rss>`;

function deps(status: number, body: string): WatchDeps {
  const fetch = (async () => new Response(body, { status })) as unknown as Fetch;
  return { fetch, cache: { get: async () => null, put: async () => undefined } };
}

describe('checking related links', () => {
  test('a feed, adding the scheme and dropping a video id', async () => {
    await expect(checkLink('feeds', 'host/f.xml#g', deps(200, FEED))).resolves.toBe('https://host/f.xml');
  });
  test('private feeds still count', async () => {
    await expect(checkLink('feeds', 'https://h/f.xml', deps(401, ''))).resolves.toBe('https://h/f.xml');
    await expect(checkLink('videos', 'https://h/f.xml#g', deps(401, ''))).resolves.toBe('https://h/f.xml#g');
  });
  test('something that is not a feed', async () => {
    await expect(checkLink('feeds', 'https://h/x', deps(200, '<html></html>'))).rejects.toThrow(/isn't an srv feed/);
  });
  test('a video that exists', async () => {
    await expect(checkLink('videos', 'https://h/f.xml#g', deps(200, FEED))).resolves.toBe('https://h/f.xml#g');
  });
  test('a video that does not', async () => {
    await expect(checkLink('videos', 'https://h/f.xml#nope', deps(200, FEED))).rejects.toThrow(/has no video "nope"/);
  });
  test('not a video link', async () => {
    await expect(checkLink('videos', 'https://h/f.xml', deps(200, FEED))).rejects.toThrow(/isn't an srv video link/);
  });
  test('a host that is down says so', async () => {
    await expect(checkLink('feeds', 'https://h/f.xml', deps(500, ''))).rejects.toThrow(/Couldn't check/);
  });
});
