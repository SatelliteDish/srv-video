import { authorityOf, isOnHost, isPrivateHost, isWebUrl, originOf, signInPolicy, withScheme } from '../src/protocol/url';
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
