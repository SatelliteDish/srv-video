// Copies a feed, with its videos and pictures, from one host to another. It's how the example videos get
// from where examples/seed.sh makes them to where the site plays them from:
//
//   pnpm publish-videos http://127.0.0.1:3000/video/feeds/patterns.xml https://videos.srv-video.org admin.pem
//
// The key is for an admin of the host they're going to. `srv-host account export` gives yours. Running it
// again only copies what's missing.
import { constants, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { setTimeout as wait } from 'node:timers/promises';

import { fetchFeed } from '@srv-video/react/feed';

import { SITE } from '../lib/site.ts';

const [from, to, keyFile] = process.argv.slice(2);
if (!from || !to || !keyFile) {
  console.error('Say which feed to copy, which host to copy it to, and where the key is:\n  pnpm publish-videos FEED HOST KEY.pem');
  process.exit(2);
}
const base = to.replace(/\/+$/, '');

async function call<T>(method: string, path: string, token?: string, body?: unknown): Promise<T> {
  const isFile = body instanceof Uint8Array;
  const response = await fetch(base + path, {
    method,
    headers: { ...(token && { authorization: `Bearer ${token}` }), ...(body !== undefined && !isFile && { 'content-type': 'application/json' }) },
    body: body === undefined ? undefined : isFile ? (body as Uint8Array<ArrayBuffer>) : JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${path} was refused with ${response.status}: ${text.slice(0, 300)}`);
  return (text ? JSON.parse(text) : undefined) as T;
}

async function download(url: string): Promise<Uint8Array> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} gave ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

// As in the format: https://srv-video.org/ns/1.0#accounts-logging-in
const key = createPrivateKey(readFileSync(keyFile));
const public_key = createPublicKey(key).export({ type: 'spki', format: 'pem' });
const { host, pathname } = new URL(base);
const audience = (host + pathname.replace(/\/+$/, '')).toLowerCase();

const { nonce } = await call<{ nonce: string }>('POST', '/api/v1/auth/challenge', undefined, { public_key });
const signature = sign('sha256', Buffer.from(`srv-auth-v1\n${audience}\n${nonce}`), { key, padding: constants.RSA_PKCS1_PSS_PADDING, saltLength: 32 }).toString('base64');
const { token, is_admin } = await call<{ token: string; is_admin: boolean }>('POST', '/api/v1/auth/token', undefined, { public_key, nonce, audience, signature });
if (!is_admin) throw new Error("That account isn't an admin there. Put its fingerprint in infra/config.local.json and deploy again");

const feed = await fetchFeed(from);
const slug = basename(new URL(from).pathname, '.xml');
const feeds = await call<{ slug: string }[]>('GET', '/api/v1/feeds', token);
if (!feeds.some((f) => f.slug === slug)) {
  await call('POST', '/api/v1/feeds', token, { slug, owner_key: public_key, title: feed.title, link: SITE, description: feed.description, image: null, related: [] });
  console.log(`Made the feed "${feed.title}"`);
}

interface Listed { id: string; status: string; status_error: string | null; has_thumbnail: boolean; meta: { title: string } }
const listed = async () => (await call<{ videos: Listed[] }>('GET', `/api/v1/feeds/${slug}/videos`, token)).videos;
const already = new Set((await listed()).filter((v) => v.status !== 'failed').map((v) => v.meta.title));

// The oldest first, so that they end up in the same order.
for (const { meta, sources } of feed.videos.toReversed()) {
  if (already.has(meta.title)) continue;
  console.log(`Copying "${meta.title}"`);
  const video = await download(sources[0].url);
  const references = Object.fromEntries(meta.references.map(({ title, urls }) => [title, urls]));
  const upload = await call<{ id: string; part_size: number; part_count: number }>('POST', `/api/v1/feeds/${slug}/uploads`, token, {
    meta: { title: meta.title, description: meta.description, thumbnail: null, tags: meta.tags, related: [], references }, size: video.length,
  });
  const parts = [];
  for (let number = 1; number <= upload.part_count; number++) {
    const { parts: [{ url }] } = await call<{ parts: { url: string }[] }>('POST', `/api/v1/uploads/${upload.id}/parts`, token, { numbers: [number] });
    const start = (number - 1) * upload.part_size;
    // No login, as this can be going straight to S3.
    const response = await fetch(url.startsWith('/') ? base + url : url, { method: 'PUT', body: video.slice(start, start + upload.part_size) as Uint8Array<ArrayBuffer> });
    if (!response.ok) throw new Error(`Part ${number} was refused with ${response.status}`);
    parts.push({ number, etag: response.headers.get('etag') });
  }
  const { id } = await call<{ id: string }>('POST', `/api/v1/uploads/${upload.id}/complete`, token, { parts });
  if (meta.thumbnail) await call('PUT', `/api/v1/videos/${id}/thumbnail`, token, await download(meta.thumbnail));
  // Videos uploaded in the same second could end up in either order.
  await wait(1100);
}

process.stdout.write('Waiting for them to be converted');
for (;;) {
  const videos = await listed();
  const failed = videos.filter((v) => v.status === 'failed');
  if (failed.length) throw new Error(`\n${failed.map((v) => `"${v.meta.title}" couldn't be converted: ${v.status_error}`).join('\n')}`);
  if (videos.every((v) => v.status === 'ready')) break;
  process.stdout.write('.');
  await wait(3000);
}
console.log(`\nDone. The feed is ${base}/feeds/${slug}.xml`);
