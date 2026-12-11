// Drives a real srv-daemon: skipped unless SRV_TEST_HOST and SRV_TEST_ADMIN_PEM are set. Proves
// the wire format, signatures and access rules match the server, not just this port of them.
import fs from 'node:fs';

import { ApiClient, type ClientOptions } from '../src/api/client';
import { createJsCrypto } from '../src/crypto/jsCrypto';
import { ApiError, checkIsHost, errorMessage } from '../src/api/http';
import { hasAccessTokens } from '../src/protocol/feed';
import { qualities } from '../src/protocol/qualities';
import { spkiDer } from '../src/protocol/ownerKey';
import { sendFromMemory, sendMissingParts } from '../src/host/parts';
import { fetchResolutions, type FeedCache, type WatchDeps } from '../src/watch/fetch';
import { loadFeed, LoadError } from '../src/watch/loadFeed';
import { newAccount, nodeAccount } from './nodeAccount';
import crypto from 'node:crypto';

const HOST = process.env.SRV_TEST_HOST;
const PEM = process.env.SRV_TEST_ADMIN_PEM;
const CLIP = process.env.SRV_TEST_CLIP;
const suite = HOST && PEM && CLIP ? describe : describe.skip;

const memoryCache = (): FeedCache => {
  const store = new Map();
  return { get: async (u) => store.get(u) ?? null, put: async (u, c) => void store.set(u, c) };
};
const options = (): ClientOptions => ({ fetch: globalThis.fetch, devBuild: true, trustedHttpHosts: new Set() });
const deps = (): WatchDeps => ({ fetch: globalThis.fetch, cache: memoryCache() });
const slug = (s: string) => `${s}-${crypto.randomBytes(4).toString('hex')}`;
const fields = (title: string) => ({ title, link: '', description: '', image: null, related: [] });
const meta = (title: string, tags: string[] = []) => ({ title, thumbnail: null, description: '', tags, references: {}, related: [] });

async function upload(client: ApiClient, feed: string, title: string, tags: string[] = []) {
  const clip = fs.readFileSync(CLIP!);
  const session = await client.startUpload(feed, meta(title, tags), clip.length);
  return sendMissingParts(client, session, { send: sendFromMemory(client, async (at, length) => clip.subarray(at, at + length)), onProgress: () => undefined });
}
async function untilReady(client: ApiClient, feed: string, id: string) {
  for (let i = 0; i < 120; i++) {
    const v = (await client.listVideos(feed)).find((x) => x.id === id)!;
    if (v.status === 'ready') return v;
    if (v.status === 'failed') throw new Error(`conversion failed: ${v.status_error}`);
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error('conversion timed out');
}

suite('against a real daemon', () => {
  // Jest runs the body of a skipped suite too, and setting up needs a real host and key.
  if (!(HOST && PEM && CLIP)) {
    test.skip('needs SRV_TEST_HOST, SRV_TEST_ADMIN_PEM and SRV_TEST_CLIP', () => {});
    return;
  }
  const admin = nodeAccount(fs.existsSync(PEM ?? '') ? fs.readFileSync(PEM!, 'utf8') : '', 'Admin');
  const client = new ApiClient(HOST!, admin, options());
  const stranger = newAccount('Stranger');
  const member = newAccount('Member');
  const feedSlug = slug('main');
  let videoId = '';
  let feedUrl = '';

  beforeAll(async () => {
    await client.createFeed(feedSlug, fields('Main'));
    feedUrl = client.feedUrl(feedSlug);
    const v = await upload(client, feedSlug, 'First', ['cats']);
    videoId = v.id;
    await untilReady(client, feedSlug, v.id);
  }, 120_000);

  test('logs in with the signature hosts expect', async () => {
    const s = await client.currentSession();
    expect(s.isAdmin).toBe(true);
    expect(s.fingerprint).toBe(admin.fingerprint);
  });

  test('concurrent callers share one login', async () => {
    const fresh = new ApiClient(HOST!, newAccount(), options());
    const [a, b, c] = await Promise.all([fresh.currentSession(), fresh.currentSession(), fresh.currentSession()]);
    expect(a.token).toBe(b.token);
    expect(b.token).toBe(c.token);
  });

  test('a rejected token logs in again once', async () => {
    const fresh = new ApiClient(HOST!, admin, options());
    await fresh.currentSession();
    (fresh as unknown as { session: { token: string } }).session.token = 'not-a-token';
    expect(Array.isArray(await fresh.listFeeds())).toBe(true);
  });

  test('a login for another host is refused', async () => {
    const { nonce } = await (await fetch(`${HOST}/api/v1/auth/challenge`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ public_key: admin.publicKeyPem }) })).json() as { nonce: string };
    const res = await fetch(`${HOST}/api/v1/auth/token`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ public_key: admin.publicKeyPem, nonce, audience: 'elsewhere.example', signature: admin.sign(`srv-auth-v1\nelsewhere.example\n${nonce}`) }) });
    expect(res.status).toBe(401);
    expect((await res.json() as { error: string }).error).toMatch(/different host/);
  });

  test('tokens never go to another host', async () => {
    await expect(client.fetchFeedXml('https://evil.example/feeds/a.xml')).rejects.toThrow(/isn't on/);
    await expect(client.postComment('https://evil.example/c', 'v', null, 'hi')).rejects.toThrow(/isn't on/);
    await expect(client.rate('https://evil.example/r', 'v', 'like')).rejects.toThrow(/isn't on/);
  });

  test('parses a real feed, and rebuilds the owner fingerprint', async () => {
    const { feed, member: isMember } = await loadFeed(feedUrl, null, deps());
    expect(isMember).toBe(false);
    expect(feed.title).toBe('Main');
    const v = feed.videos.find((x) => x.guid === videoId)!;
    expect(v.meta.title).toBe('First');
    expect(v.meta.tags).toEqual(['cats']);
    expect(v.sources[0].mime).toBe('video/mp4');
    const hash = crypto.createHash('sha256').update(spkiDer(feed.owner!.modulus, feed.owner!.exponent)).digest('hex');
    expect(hash).toBe(admin.fingerprint);
  });

  test('qualities come from the real playlist', async () => {
    const { feed } = await loadFeed(feedUrl, null, deps());
    const v = feed.videos.find((x) => x.guid === videoId)!;
    const hls = v.sources.find((s) => s.mime === 'application/vnd.apple.mpegurl')!;
    const q = qualities(v.sources, await fetchResolutions(hls.url, globalThis.fetch));
    expect(q.map((x) => x.label)).toEqual(['720p (original)', '480p']);
    expect((await fetch(q[1].url)).status).toBe(200);
  });

  test('comments, replies, ratings and views', async () => {
    const { feed } = await loadFeed(feedUrl, null, deps());
    const v = feed.videos.find((x) => x.guid === videoId)!;
    const you = new ApiClient(HOST!, stranger, options());

    const top = await you.postComment(v.commentUrl!, videoId, null, '  héllo 😀\nsecond line ');
    expect(top.body).toBe('héllo 😀\nsecond line');
    expect(top.name).toBe('Stranger');
    const reply = await you.postComment(v.commentUrl!, videoId, top.id, 'a reply');
    expect(reply.parent).toBe(top.id);

    const summary = await you.rate(v.ratingUrl!, videoId, 'like');
    expect(summary).toMatchObject({ likes: 1, mine: 'like' });
    await new Promise((r) => setTimeout(r, 2));
    expect(await you.rate(v.ratingUrl!, videoId, null)).toMatchObject({ likes: 0 });

    expect(await you.rateComment(top.id, 'dislike')).toMatchObject({ dislikes: 1, mine: 'dislike' });
    const listed = await you.myComments(v.commentUrl!);
    expect(listed.find((c) => c.id === top.id)?.rating.mine).toBe('dislike');

    const before = (await (await fetch(v.viewsUrl!)).json() as { views: number }).views;
    const after = (await (await fetch(v.viewsUrl!, { method: 'POST' })).json() as { views: number }).views;
    expect(after).toBe(before + 1);

    // A stranger can't delete someone else's, but the feed's owner can.
    const other = new ApiClient(HOST!, member, options());
    await expect(other.deleteComment(reply.id)).rejects.toMatchObject({ kind: 'forbidden' });
    await client.deleteComment(reply.id);
    await you.deleteComment(top.id);
  });

  test('the JavaScript crypto used in Expo Go signs what hosts accept', async () => {
    const jsImpl = createJsCrypto((count) => new Uint8Array(crypto.randomBytes(count)));
    const pair = jsImpl.importKey(crypto.generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs8', format: 'pem' }) as string);
    const you = new ApiClient(HOST!, {
      publicKeyPem: pair.publicKeyPem, fingerprint: pair.fingerprint, username: 'Expo Gó 😀',
      sign: (message) => jsImpl.signPss(pair.privateKeyPem, message),
    }, options());
    expect((await you.currentSession()).fingerprint).toBe(pair.fingerprint);
    const { feed } = await loadFeed(feedUrl, null, deps());
    const v = feed.videos.find((x) => x.guid === videoId)!;
    const comment = await you.postComment(v.commentUrl!, videoId, null, 'signed in JS 😀\nhéllo');
    expect(comment.name).toBe('Expo Gó 😀');
    expect(await you.rateComment(comment.id, 'like')).toMatchObject({ likes: 1, mine: 'like' });
    expect(await you.rate(v.ratingUrl!, videoId, 'like')).toMatchObject({ mine: 'like' });
    await you.rate(v.ratingUrl!, videoId, null);
    await you.deleteComment(comment.id);
  });

  test('a stale rating is refused', async () => {
    const { feed } = await loadFeed(feedUrl, null, deps());
    const v = feed.videos.find((x) => x.guid === videoId)!;
    let t = Date.now();
    const you = new ApiClient(HOST!, newAccount(), { ...options(), now: () => t });
    await you.rate(v.ratingUrl!, videoId, 'like');
    t -= 1000;
    await expect(you.rate(v.ratingUrl!, videoId, 'dislike')).rejects.toBeInstanceOf(ApiError);
  });

  test('a phone clock far off gives a clear error', async () => {
    const { feed } = await loadFeed(feedUrl, null, deps());
    const v = feed.videos.find((x) => x.guid === videoId)!;
    const skewed = new ApiClient(HOST!, newAccount(), { ...options(), now: () => Date.now() - 3_600_000 });
    await expect(skewed.rate(v.ratingUrl!, videoId, 'like')).rejects.toMatchObject({ kind: 'invalid' });
  });

  test('private feeds: anonymous, not listed, listed', async () => {
    const s = slug('private');
    await client.createFeed(s, fields('Secret'));
    const v = await upload(client, s, 'Hidden');
    await untilReady(client, s, v.id);
    await client.setAccess(s, 'private');
    await client.setAccessList(s, 'allow', [{ fingerprint: member.fingerprint, note: 'Patreon: jane' }]);
    const url = client.feedUrl(s);

    await expect(loadFeed(url, null, deps())).rejects.toMatchObject({ reason: 'sign-in' });
    const notListed = () => new ApiClient(HOST!, stranger, options());
    await expect(loadFeed(url, notListed, deps())).rejects.toBeInstanceOf(LoadError);
    await expect(loadFeed(url, notListed, deps())).rejects.toMatchObject({ reason: 'not-listed' });

    const cache = memoryCache();
    const { feed, member: isMember } = await loadFeed(url, () => new ApiClient(HOST!, member, options()), { fetch: globalThis.fetch, cache });
    expect(isMember).toBe(true);
    expect(feed.access).toBe('private');
    expect(hasAccessTokens(feed)).toBe(true);
    expect(await cache.get(url)).toBeNull(); // Tokens must never be cached.
    expect((await fetch(feed.videos[0].sources[0].url, { headers: { range: 'bytes=0-99' } })).status).toBe(206);
    expect((await fetch(`${HOST}/stream/${v.id}`)).status).toBe(401);
  }, 120_000);

  test('teaser feeds: videos locked until you are a member', async () => {
    const s = slug('teaser');
    await client.createFeed(s, fields('Teaser'));
    const v = await upload(client, s, 'Preview');
    await untilReady(client, s, v.id);
    await client.setAccess(s, 'teaser');
    await client.setAccessList(s, 'allow', [{ fingerprint: member.fingerprint, note: '' }]);
    const url = client.feedUrl(s);

    const anon = await loadFeed(url, null, deps());
    expect(anon.member).toBe(false);
    expect(anon.feed.videos[0].meta.title).toBe('Preview');
    const out = await loadFeed(url, () => new ApiClient(HOST!, stranger, options()), deps());
    expect(out.member).toBe(false);
    const inn = await loadFeed(url, () => new ApiClient(HOST!, member, options()), deps());
    expect(inn.member).toBe(true);
    expect(hasAccessTokens(inn.feed)).toBe(true);
  }, 120_000);

  test('managing feeds, videos and lists', async () => {
    const s = slug('manage');
    const created = await client.createFeed(s, { ...fields('Manage'), description: 'd', related: ['https://o.example/f.xml'] });
    expect(created).toMatchObject({ slug: s, title: 'Manage', owner: admin.fingerprint, access: 'public', has_image_file: false });
    expect((await client.updateFeed(s, { ...fields('Renamed'), link: 'https://x.example' })).title).toBe('Renamed');

    const v = await upload(client, s, 'Clip');
    const edited = await client.updateVideo(v.id, { ...meta('Edited', ['t']), description: 'new' });
    expect(edited.meta).toMatchObject({ title: 'Edited', tags: ['t'], description: 'new' });
    // Partial metadata must be rejected: this is why VideoMetadata always sends every field.
    await expect(client.authed(`${HOST}/api/v1/videos/${v.id}`, { method: 'PUT', headers: { 'content-type': 'application/json' }, body: '{"title":"x"}' })).rejects.toBeInstanceOf(ApiError);

    const lists = await client.setAccessList(s, 'block', [{ fingerprint: stranger.fingerprint, note: 'spam' }]);
    expect(lists.block).toEqual([{ fingerprint: stranger.fingerprint, note: 'spam' }]);
    expect(lists.allow).toEqual([]);
    expect((await client.setAccess(s, 'private')).access).toBe('private');
    expect((await client.accessLists(s)).block.length).toBe(1); // Kept while unused.
    await client.setAccess(s, 'public');

    // Added after uploading, which is how the app sends a thumbnail with a streamed video.
    const png = Uint8Array.from(Buffer.from('89504e470d0a1a0a696d616765', 'hex'));
    const withThumb = await client.setVideoThumbnail(v.id, png);
    expect(withThumb.has_thumbnail).toBe(true);
    await expect(client.setVideoThumbnail(v.id, Uint8Array.from([1, 2, 3]))).rejects.toMatchObject({ kind: 'invalid' });
    await expect(new ApiClient(HOST!, stranger, options()).setVideoThumbnail(v.id, png)).rejects.toMatchObject({ kind: 'forbidden' });
    expect((await client.setFeedImage(s, png)).has_image_file).toBe(true);

    await client.deleteVideo(v.id);
    expect((await client.listVideos(s)).find((x) => x.id === v.id)).toBeUndefined();
    await client.deleteFeed(s);
    await expect(client.getFeed(s)).rejects.toMatchObject({ kind: 'not-found' });
  }, 120_000);

  test('an interrupted upload carries on', async () => {
    const s = slug('resume');
    await client.createFeed(s, fields('Resume'));
    const clip = fs.readFileSync(CLIP!);
    const session = await client.startUpload(s, meta('Resumed'), clip.length);
    const read = async (at: number, length: number) => clip.subarray(at, at + length);
    await client.abortUpload((await client.startUpload(s, meta('Given up'), 10)).id);

    // A connection that fails over and over gives up, keeping the session.
    const failing = new ApiClient(HOST!, admin, { ...options(), fetch: async (url, init) => {
      if (init?.method === 'PUT') throw new TypeError('Network request failed');
      return globalThis.fetch(url, init);
    } });
    const waits: number[] = [];
    await expect(sendMissingParts(failing, session, { send: sendFromMemory(failing, read), onProgress: () => undefined, wait: async (ms) => { waits.push(ms); } })).rejects.toThrow(/Network request failed/);
    expect(waits).toEqual([2000, 4000, 8000, 16000]);

    const seen: number[] = [];
    const info = await sendMissingParts(client, await client.uploadSession(session.id), { send: sendFromMemory(client, read), onProgress: (sent) => seen.push(sent) });
    expect(info.id).toBe(session.id);
    expect(seen.at(-1)).toBe(clip.length);
    await client.deleteVideo(info.id);
    await client.deleteFeed(s);
  }, 120_000);

  test('non-admins see their limits, not a crash', async () => {
    const you = new ApiClient(HOST!, newAccount(), options());
    expect(await you.listFeeds()).toEqual([]);
    await expect(you.serverStatus()).rejects.toMatchObject({ kind: 'forbidden' });
    await expect(you.createFeed(slug('nope'), fields('x'))).rejects.toMatchObject({ kind: 'forbidden' });
    await expect(you.health()).rejects.toMatchObject({ kind: 'forbidden' });
    await expect(fetch(`${HOST}/api/v1/health`).then(checkIsHost)).resolves.toBe(true);
  });

  test('errors from the stream route become messages', async () => {
    const res = await fetch(`${HOST}/stream/does-not-exist`);
    expect(res.status).toBe(404);
    expect(errorMessage(404, await res.text())).toBeTruthy();
  });
});
