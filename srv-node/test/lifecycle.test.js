// What's particular to being inside Node, which srv-conformance can't see from outside: mainly that
// the process gets to exit. Each case runs in a process of its own, so a hang shows up as a timeout.
const { spawnSync } = require('node:child_process');
const { mkdtempSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const test = require('node:test');
const assert = require('node:assert');

const setup = `
  const { createSrv, sharedSrv } = require(${JSON.stringify(join(__dirname, '..'))});
  const config = { publicUrl: 'http://127.0.0.1:1/video', dataDir: process.env.DATA_DIR, transcoding: false };
  const srv = createSrv(config);
  const request = (path, init) => new Request('http://127.0.0.1:1/video' + path, init);
  const stream = (bytes) => new ReadableStream({ start(c) { c.enqueue(new Uint8Array(bytes)); } }); // never ends
`;

function run(body, timeout = 15000) {
  const dataDir = mkdtempSync(join(tmpdir(), 'srv-node-test-'));
  const result = spawnSync(process.execPath, ['-e', `${setup}\n(async () => {\n${body}\n})().catch((e) => { console.error(e); process.exit(3); });`], {
    env: { ...process.env, DATA_DIR: dataDir },
    encoding: 'utf8',
    timeout,
  });
  assert.notStrictEqual(result.signal, 'SIGTERM', `it didn't exit by itself. ${result.stdout} ${result.stderr}`);
  assert.strictEqual(result.status, 0, result.stderr);
  return result.stdout.trim();
}

test('requests get answers, under the mount path', () => {
  const out = run(`
    const health = await srv.fetch(request('/api/v1/health'));
    console.log(health.status, (await health.json()).features.server_control);
    const missing = await srv.fetch(request('/nothing-here'));
    console.log(missing.status);
    srv.close();
  `);
  assert.strictEqual(out, '200 false\n404');
});

test('it needs to know where it is', () => {
  run(`
    for (const config of [{}, { publicUrl: 'http://a.example' }, { dataDir: '/tmp' }]) {
      try { createSrv(config); console.error('accepted', config); process.exit(1); } catch (e) { if (!(e instanceof TypeError)) throw e; }
    }
    srv.close();
  `);
});

test('the process exits once closed, with nothing having happened', () => {
  run('srv.close();');
});

test('it exits with an upload stalled partway', () => {
  run(`
    const pending = srv.fetch(request('/api/v1/feeds/none/videos', { method: 'PUT', body: stream(1000), duplex: 'half' }));
    await new Promise((resolve) => setTimeout(resolve, 100));
    srv.close();
    await pending.then((r) => r.body && r.body.cancel(), () => {});
  `);
});

test('it exits with a response nobody finished reading', () => {
  run(`
    const health = await srv.fetch(request('/api/v1/health'));
    const reader = health.body.getReader();
    await reader.read();
    srv.close();
  `);
});

test('closing twice is fine, and requests afterwards are refused rather than hanging', () => {
  const out = run(`
    srv.close();
    srv.close();
    const answered = await srv.fetch(request('/api/v1/health')).then(() => 'answered', () => 'refused');
    console.log(answered);
  `);
  assert.strictEqual(out, 'refused');
});

test('a client going away stops the request', () => {
  const out = run(`
    const stop = new AbortController();
    const answer = await srv.fetch(request('/api/v1/health', { signal: stop.signal }));
    const reader = answer.body.getReader();
    stop.abort(new Error('gone'));
    const ended = await Promise.race([
      (async () => { try { for (;;) { const { done } = await reader.read(); if (done) return 'ended'; } } catch { return 'ended'; } })(),
      new Promise((resolve) => setTimeout(() => resolve('still going'), 3000)),
    ]);
    console.log(ended);
    srv.close();
  `);
  assert.strictEqual(out, 'ended');
});

test('a shared host is the same one each time', () => {
  const out = run(`
    srv.close();
    const shared = sharedSrv({ ...config, publicUrl: 'http://127.0.0.1:2/video' });
    console.log(shared === sharedSrv({ ...config, publicUrl: 'http://127.0.0.1:2/video' }));
    shared.close();
  `);
  assert.strictEqual(out, 'true');
});

test('it works in a worker thread, closing without taking the rest down', () => {
  const out = run(`
    const { Worker } = require('node:worker_threads');
    const code = ${JSON.stringify(`
      const { createSrv } = require(${JSON.stringify(join(__dirname, '..'))});
      const { parentPort, workerData } = require('node:worker_threads');
      const srv = createSrv({ publicUrl: 'http://127.0.0.1:1/w', dataDir: workerData, transcoding: false });
      srv.fetch(new Request('http://127.0.0.1:1/w/api/v1/health')).then(async (r) => { await r.text(); srv.close(); parentPort.postMessage(r.status); });
    `)};
    const status = await new Promise((resolve, reject) => {
      const worker = new Worker(code, { eval: true, workerData: process.env.DATA_DIR + '-worker' });
      worker.once('message', resolve);
      worker.once('error', reject);
    });
    const here = await srv.fetch(request('/api/v1/health'));
    console.log(status, here.status);
    await here.text();
    srv.close();
  `);
  assert.strictEqual(out, '200 200');
});
