import { audienceOf, authorityOf, baseOf, hostBaseOf, isOnHost, isPrivateHost, isWebUrl, originOf, parseOrigin, signInPolicy, withScheme } from '../src/protocol/url';
import { feedUrlOf, formatVideoRef, parseVideoRef } from '../src/protocol/links';

describe('authorityOf matches srv-core', () => {
  test.each([
    ['https://Videos.Example/path?q', 'videos.example'],
    ['http://127.0.0.1:8080', '127.0.0.1:8080'],
    ['http://user@host:1/x', 'host:1'],
  ])('%s', (url, expected) => expect(authorityOf(url)).toBe(expected));
});

describe('originOf drops default ports', () => {
  test.each([
    ['https://Host.Example:443/feeds/a.xml', 'https://host.example'],
    ['http://host.example:80/x', 'http://host.example'],
    ['http://host.example:8080/x', 'http://host.example:8080'],
    ['https://host.example:80/x', 'https://host.example:80'],
    ['http://[FD00::1]:9000/x', 'http://[fd00::1]:9000'],
  ])('%s', (url, expected) => expect(originOf(url)).toBe(expected));
  test('rejects non-web URLs', () => {
    for (const bad of ['ftp://x/y', 'not a url', 'https://']) expect(originOf(bad)).toBeNull();
  });
});

test('isWebUrl matches srv-core', () => {
  for (const ok of ['https://b/f.xml', 'http://c/f.xml']) expect(isWebUrl(ok)).toBe(true);
  for (const bad of ['youtube.com/x', 'https://', 'https:///x', 'https://a b', 'file:///etc/passwd', 'javascript:alert(1)']) expect(isWebUrl(bad)).toBe(false);
});

test('withScheme adds https only when none is given', () => {
  expect(withScheme(' host/feeds/a.xml ')).toBe('https://host/feeds/a.xml');
  expect(withScheme('http://host')).toBe('http://host');
});

describe('audienceOf matches srv-core', () => {
  test.each([
    ['https://Videos.Example', 'videos.example'],
    ['https://videos.example/', 'videos.example'],
    ['http://127.0.0.1:8080/Video/?q#f', '127.0.0.1:8080/video'],
    ['https://a.example/x/y/', 'a.example/x/y'],
  ])('%s', (url, expected) => expect(audienceOf(url)).toBe(expected));
});

describe('hostBaseOf finds the host from any URL on it, like for_url', () => {
  test.each([
    ['https://a.example/feeds/x.xml', 'https://a.example'],
    ['https://a.example/video/feeds/x.xml?access=1#v', 'https://a.example/video'],
    ['https://a.example/a/b/api/v1/videos/x/comments', 'https://a.example/a/b'],
    ['https://a.example/video/api/v1/feeds/x', 'https://a.example/video'],
    ['https://a.example:8443/somewhere/else.xml', 'https://a.example:8443'],
    ['https://a.example/x/../feeds/y.xml', 'https://a.example'],
  ])('%s', (url, expected) => expect(hostBaseOf(url)).toBe(expected));
});

test('baseOf keeps the path a host is under', () => {
  expect(baseOf('https://A.example/video/')).toBe('https://a.example/video');
  expect(baseOf('https://a.example')).toBe('https://a.example');
  expect(baseOf('https://a.example:443/x?y')).toBe('https://a.example/x');
});

test('isOnHost respects the path a host is under', () => {
  const base = 'https://a.example/video';
  for (const ok of [base, `${base}/feeds/x.xml`, `${base}/x?y=1`]) expect(isOnHost(ok, base)).toBe(true);
  for (const bad of ['https://a.example', 'https://a.example/other/x', 'https://a.example/videos/x',
    `${base}/../other/x`, `${base}/%2e%2e/other/x`, `${base}/..\\other`, 'https://a.example.evil.test/video/x',
    'https://a.example:8443/video/x', 'http://a.example/video/x', 'https://a.example/video@evil.test/x']) {
    expect(isOnHost(bad, base)).toBe(false);
  }
});

test('isOnHost stops lookalike hosts from getting tokens', () => {
  expect(isOnHost('https://a.example/x', 'https://a.example')).toBe(true);
  expect(isOnHost('https://a.example', 'https://a.example')).toBe(true);
  expect(isOnHost('https://a.example.evil.test/x', 'https://a.example')).toBe(false);
  expect(isOnHost('https://a.example:8443/x', 'https://a.example')).toBe(false);
  expect(isOnHost('https://b.example/x', 'https://a.example')).toBe(false);
});

describe('private hosts', () => {
  test.each(['10.0.0.1', '172.16.0.1', '172.31.255.255', '192.168.1.5', '169.254.1.1', 'nas.local', '[fd00::1]', '[fc00::1]', '[fe80::1]'])('%s is private', (h) => expect(isPrivateHost(h)).toBe(true));
  test.each(['8.8.8.8', '172.32.0.1', '172.15.0.1', '192.169.0.1', 'example.com', 'local', 'evil.local.example.com', '[2001:db8::1]', '999.0.0.1', '127.0.0.1', 'localhost'])('%s is not', (h) => expect(isPrivateHost(h)).toBe(false));
});

describe('sign-in policy', () => {
  test('https is always fine', () => expect(signInPolicy('https://x.example', false).kind).toBe('allowed'));
  test('public http is refused in release', () => expect(signInPolicy('http://x.example', false).kind).toBe('refused'));
  test('LAN http asks first', () => expect(signInPolicy('http://192.168.1.5:8080/f', false)).toEqual({ kind: 'warn', authority: '192.168.1.5:8080' }));
  test('dev builds allow http', () => expect(signInPolicy('http://x.example', true).kind).toBe('allowed'));
  test('other schemes are refused even in dev', () => expect(signInPolicy('ftp://x', true).kind).toBe('refused'));
});

describe('video links', () => {
  test('parses and prints', () => {
    const r = parseVideoRef(' https://host.example/feeds/cats.xml#a1B2c3 ')!;
    expect(r).toEqual({ feedUrl: 'https://host.example/feeds/cats.xml', guid: 'a1B2c3' });
    expect(formatVideoRef(r)).toBe('https://host.example/feeds/cats.xml#a1B2c3');
  });
  test('finds the feed a URL is about', () => {
    expect(feedUrlOf('https://host/feeds/cats.xml#a1B2c3')).toBe('https://host/feeds/cats.xml');
    expect(feedUrlOf(' https://host/feeds/cats.xml ')).toBe('https://host/feeds/cats.xml');
  });
  test.each(['https://youtube.com/watch?v=x', 'ftp://host/feed.xml#a', 'https://host/feed.xml#', '#abc', 'https://#abc', 'https://host/feed.xml#a b'])('rejects %s', (bad) => expect(parseVideoRef(bad)).toBeNull());
});

describe('URLs another parser could read differently', () => {
  const tricks = [
    'https://evil.test\\@good.example/api/v1/videos/x/comments',
    'https://evil.test\\.good.example/api/v1/videos/x/comments',
    'https://good.example\\api/v1/videos/x/comments',
    'https://evil.test\t@good.example/api/v1/videos/x/comments',
    'https://evil.test@good.example/api/v1/videos/x/comments',
    'https://user:pass@good.example/api/v1/videos/x/comments',
  ];
  it.each(tricks)('%s is not on the host', (url) => {
    expect(isOnHost(url, 'https://good.example')).toBe(false);
    expect(parseOrigin(url)).toBeNull();
  });
  it('still accepts ordinary URLs', () => {
    expect(isOnHost('https://good.example/api/v1/videos/x/comments?a=b@c', 'https://good.example')).toBe(true);
  });
});
