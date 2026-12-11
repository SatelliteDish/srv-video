import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import { MAX_DATA, MAX_TOTAL, SESSION_SECONDS } from '../relay/protocol.ts';
import { drawSequence } from '../lib/sequence.ts';

const site = join(import.meta.dirname, '..');

interface Request { uri: string; headers: { host: { value: string } } }
const router = new Function(`${readFileSync(join(site, 'infra/router.js'), 'utf8')}; return handler`)() as (event: { request: Request }) => Partial<Request> & { statusCode?: number; headers: Record<string, { value: string }> };
const at = (uri: string, host = 'srv-video.org') => {
  const result = router({ request: { uri, headers: { host: { value: host } } } });
  return result.statusCode ? `${result.statusCode} ${result.headers.location.value}` : result.uri;
};

test('addresses lead to files', () => {
  assert.equal(at('/'), '/index.html');
  assert.equal(at('/ns/1.0'), '/ns/1.0.html', 'the namespace, which has to be there without a redirect');
  assert.equal(at('/docs/hosting/https'), '/docs/hosting/https.html');
  for (const file of ['/_next/static/a.b-1.js', '/site.json', '/demo/next/index.html', '/fonts/a.woff2']) assert.equal(at(file), file);
  assert.equal(at('/docs/'), '301 https://srv-video.org/docs');
  assert.equal(at('//elsewhere.example/'), '301 https://srv-video.org//elsewhere.example', 'never to another site');
  assert.equal(at('/ns/1.0', 'www.srv-video.org'), '301 https://srv-video.org/ns/1.0');
});

test("diagrams only draw what they're able to", () => {
  const start = 'sequenceDiagram\nparticipant A as One <1>\nparticipant B as Two\n';
  const svg = drawSequence(`${start}A->>B: hello & welcome\nB-->>A: thanks\nNote over A: done`);
  assert.match(svg, /One &lt;1&gt;/);
  assert.match(svg, /hello &amp; welcome/);
  assert.match(svg, /class="arrow reply"/);
  assert.throws(() => drawSequence(`${start}loop Every minute`), /can't have this/);
  assert.throws(() => drawSequence(`${start}A->>C: hello`), /Nobody in this diagram/);
});

test('the transfer page says what the server does', () => {
  const page = readFileSync(join(site, 'app/transfer/protocol.md'), 'utf8');
  const examples = JSON.parse(/```json\n(\{[^`]+\})\n```/.exec(page)![1]) as unknown;
  assert.deepEqual(examples, JSON.parse(readFileSync(join(site, '../core/src/transfer/examples.json'), 'utf8')));
  for (const limit of [`${SESSION_SECONDS / 60} minutes`, `${MAX_DATA.toLocaleString('en')} characters`, `${MAX_TOTAL.toLocaleString('en')} characters`]) assert.ok(page.includes(limit), limit);
  for (const [, code] of readFileSync(join(site, 'relay/protocol.ts'), 'utf8').matchAll(/^\s+\| '([\w-]+)'/gm)) assert.ok(page.includes(`| \`${code}\` |`), code);
});
