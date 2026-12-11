// Checks that the deployed site works, all of it, from outside:
//
//   pnpm check-live                       https://srv-video.org
//   pnpm check-live https://d111.cloudfront.net
//
// The last check is a real transfer between two devices, both of which are this.
import assert from 'node:assert/strict';
import { hostname } from 'node:os';

import { fetchFeed } from '@srv-video/react/feed';

import { EXAMPLE_FEED, NAMESPACE, SITE, type SiteSettings } from '../lib/site.ts';
import { offer, receive } from '../relay/client.ts';

const site = (process.argv[2] ?? SITE).replace(/\/+$/, '');
const TIMEOUT = 20_000;
let failed = 0;

async function check(what: string, run: () => Promise<string | void>): Promise<void> {
  let timer: NodeJS.Timeout | undefined;
  try {
    const tooLong = new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error('It took too long')), TIMEOUT); });
    const more = await Promise.race([run(), tooLong]);
    console.log(`ok    ${what}${more ? `: ${more}` : ''}`);
  } catch (e) {
    failed++;
    const { message, cause } = e as Error;
    console.log(`FAIL  ${what}\n      ${message}${cause instanceof Error ? ` (${cause.message})` : ''}`);
  }
  clearTimeout(timer);
}

const get = async (path: string, status = 200) => {
  const response = await fetch(site + path, { redirect: 'manual' });
  assert.equal(response.status, status, `${site}${path} gave ${response.status}, instead of ${status}`);
  return response;
};

await check('the namespace defines the format, with no redirect', async () => {
  const response = await get(new URL(NAMESPACE).pathname);
  assert.match(response.headers.get('content-type') ?? '', /^text\/html/, 'It should be a web page');
  assert.match(await response.text(), /srv:RSAKeyValue/, "The format isn't in it");
});

await check('the other pages are there', async () => {
  for (const path of ['/', '/docs', '/docs/other-devices', '/examples', '/transfer', '/demo/next/index.html', '/demo/express/index.html']) await get(path);
  await get('/nothing-here', 404);
});

let settings: SiteSettings | undefined;
await check('the pages know where the rest is', async () => {
  settings = (await (await get('/site.json')).json()) as SiteSettings;
  assert.ok(settings.videos && settings.transfer, `/site.json is ${JSON.stringify(settings)}`);
  return `${settings.videos} and ${settings.transfer}`;
});

if (settings) {
  const { videos, transfer } = settings;
  await check('the example videos play, on any website', async () => {
    const url = `${videos}/feeds/${EXAMPLE_FEED}.xml`;
    const feed = await fetchFeed(url);
    assert.ok(feed.videos.length, 'There are none. See "Putting it on AWS" in README.md for how to copy them there');
    const open = await fetch(url, { headers: { origin: site } });
    assert.equal(open.headers.get('access-control-allow-origin'), '*', "Other websites can't read the feed");
    const part = await fetch(feed.videos[0].sources[0].url, { headers: { range: 'bytes=0-99' } });
    assert.equal(part.status, 206, `The newest video gave ${part.status}`);
    assert.equal((await part.arrayBuffer()).byteLength, 100);
    return `${feed.videos.length} of them`;
  });

  await check('settings can be sent from one device to another', async () => {
    const contents = crypto.getRandomValues(new Uint8Array(50_000));
    const offered = await offer(transfer);
    try {
      const received = receive(transfer, offered.code, hostname());
      // Heard about through `offered` as well, so this isn't the one to report.
      received.catch(() => {});
      assert.equal(await offered.joined(), hostname());
      await offered.send(contents);
      assert.deepEqual(Buffer.from(await received), Buffer.from(contents), 'What arrived was different');
    } finally {
      offered.cancel();
    }
  });
}

console.log(failed ? `\n${failed} failed` : '\nAll of it works');
process.exit(failed ? 1 : 0);
