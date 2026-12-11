'use strict';
// The srv video host, mounted in your own app. The native layer is a pull API that knows nothing
// about JavaScript's streams: they're built here, so that cancellation and backpressure work.
const { NativeEngine } = require('./native.js');

const NULL_BODY = new Set([101, 103, 204, 205, 304]);
// Keeps the native layer's bounded queue meaningful: at most four of these wait there.
const MAX_CHUNK = 1 << 20;
// How much to send before letting anything else run, as a fast source and handler could otherwise
// starve timers and I/O, since writing doesn't need to wait for anything.
const YIELD_EVERY = 16 << 20;

function headerPairs(headers) {
  if (!headers) return [];
  if (typeof headers.entries === 'function' || headers[Symbol.iterator]) {
    const pairs = [];
    for (const [name, value] of headers) pairs.push([name, String(value)]);
    return pairs;
  }
  return Object.entries(headers).map(([name, value]) => [name, String(value)]);
}

async function pumpRequestBody(exchange, body) {
  // destroyOnReturn: false as stopping early mustn't kill the socket before the response is written.
  const chunks = typeof body.iterator === 'function' && body.readable !== undefined ? body.iterator({ destroyOnReturn: false }) : body;
  let sinceYield = 0;
  try {
    for await (const chunk of chunks) {
      const bytes = chunk instanceof Uint8Array ? chunk : new Uint8Array(chunk);
      for (let offset = 0; offset < bytes.length; offset += MAX_CHUNK) {
        const part = bytes.length <= MAX_CHUNK ? bytes : bytes.subarray(offset, offset + MAX_CHUNK);
        let wrote = exchange.tryWrite(part);
        while (wrote === 0) {
          if (!(await exchange.writable())) { wrote = -1; break; }
          wrote = exchange.tryWrite(part);
        }
        if (wrote < 0) return; // the handler stopped reading, and leaving the loop cancels the source
        sinceYield += part.length;
        if (sinceYield >= YIELD_EVERY) {
          sinceYield = 0;
          await new Promise(setImmediate);
        }
      }
    }
    exchange.finishBody();
  } catch (e) {
    exchange.abortBody(String((e && e.message) || e));
  }
}

function responseStream(exchange) {
  let controller;
  let cancelled = false;
  const stream = new ReadableStream({
    type: 'bytes',
    start(c) { controller = c; },
    async pull(c) {
      try {
        const chunk = await exchange.read();
        if (cancelled) return;
        if (chunk === null) {
          c.close();
          // A pending BYOB read is only released by this, and would otherwise hang forever.
          if (c.byobRequest) c.byobRequest.respond(0);
        } else c.enqueue(chunk);
      } catch (e) {
        if (!cancelled) c.error(e);
      }
    },
    cancel() { cancelled = true; exchange.cancel(); },
  }, { highWaterMark: 0 });
  return {
    stream,
    abort(reason) {
      if (cancelled) return;
      cancelled = true;
      exchange.cancel();
      try { controller.error(reason); } catch { /* It's already finished. */ }
    },
  };
}

async function handle(engine, { method = 'GET', url, headers, body = null, signal }) {
  const exchange = engine.startExchange(method, url, headerPairs(headers), body != null);
  if (body != null) pumpRequestBody(exchange, body);
  let stream = null;
  if (signal) {
    if (signal.aborted) { exchange.cancel(); throw signal.reason; }
    signal.addEventListener('abort', () => { if (stream) stream.abort(signal.reason); else exchange.cancel(); }, { once: true });
  }
  let head;
  try {
    head = await exchange.response();
  } catch (e) {
    if (signal && signal.aborted) throw signal.reason;
    throw e;
  }
  if (NULL_BODY.has(head.status) || method === 'HEAD') {
    exchange.cancel();
    return { status: head.status, headers: head.headers, body: null };
  }
  stream = responseStream(exchange);
  if (signal && signal.aborted) stream.abort(signal.reason);
  return { status: head.status, headers: head.headers, body: stream.stream };
}

const waitForDrain = (res) => new Promise((resolve) => {
  const done = () => { res.off('drain', done); res.off('close', done); resolve(); };
  res.once('drain', done);
  res.once('close', done);
});

/** Writes a body to a Node response, waiting whenever the client can't keep up. */
async function writeBody(res, body) {
  if (!body) return res.end();
  const reader = body.getReader();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (res.destroyed) { await reader.cancel(); return; }
      if (!res.write(value)) await waitForDrain(res);
    }
    res.end();
  } catch (e) {
    res.destroy(e);
  }
}

const flatten = (pairs) => pairs.flat();

function rawHeaderPairs(raw) {
  const pairs = [];
  for (let i = 0; i < raw.length; i += 2) pairs.push([raw[i], raw[i + 1]]);
  return pairs;
}

/**
 * Creates a host. Keep one per process, and call `close()` when shutting down.
 * @type {typeof import('./index').createSrv}
 */
function createSrv(config) {
  if (!config || !config.publicUrl) throw new TypeError('createSrv needs a publicUrl: the address the host can be reached at, including the path it is mounted under');
  if (!config.dataDir) throw new TypeError('createSrv needs a dataDir: a folder for it to keep things in');
  const publicUrl = new URL(config.publicUrl);
  const mount = publicUrl.pathname.replace(/\/+$/, '');
  const engine = new NativeEngine(config);
  let closed = false;

  /** Requests the WHATWG way, as Next.js and most other things have them. */
  async function fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname.startsWith(mount) ? url.pathname.slice(mount.length) || '/' : url.pathname;
    const answer = await handle(engine, {
      method: request.method,
      url: path + url.search,
      headers: request.headers,
      body: request.body,
      signal: request.signal,
    });
    const headers = new Headers();
    for (const [name, value] of answer.headers) headers.append(name, value);
    return new Response(answer.body, { status: answer.status, headers });
  }

  /** Middleware for Express: `app.use('/video', srv.express())`. Use it before any body parser. */
  function express() {
    return async function srvMiddleware(req, res, next) {
      const stop = new AbortController();
      res.once('close', () => { if (!res.writableFinished) stop.abort(new Error('the client went away')); });
      const hasBody = req.method !== 'GET' && req.method !== 'HEAD';
      try {
        const answer = await handle(engine, {
          method: req.method,
          url: req.url, // Express has already taken the mount path off this
          headers: rawHeaderPairs(req.rawHeaders),
          body: hasBody ? req : null,
          signal: stop.signal,
        });
        res.writeHead(answer.status, flatten(answer.headers));
        await writeBody(res, answer.body);
      } catch (e) {
        if (stop.signal.aborted) return;
        if (!res.headersSent) next(e); else res.destroy(e);
      }
    };
  }

  /** Route handlers for Next.js: `export const { GET, HEAD, POST, PUT, DELETE, OPTIONS } = srv.next();` */
  function next() {
    // Next.js would answer OPTIONS by itself, but not in a way that lets other sites show a video.
    return { GET: fetch, HEAD: fetch, POST: fetch, PUT: fetch, DELETE: fetch, OPTIONS: fetch };
  }

  /** Stops everything in progress, and background work. Node can't exit until this is called. */
  function close() {
    if (!closed) { closed = true; engine.close(); }
  }

  return { fetch, express, next, close };
}

/**
 * The same host each time, however many times this runs: in development, Next.js reloads the code
 * around it, and each host would keep running and converting.
 */
function sharedSrv(config) {
  const key = Symbol.for('srv-video.shared');
  globalThis[key] ??= new Map();
  const id = `${config.publicUrl}|${config.dataDir}`;
  if (!globalThis[key].has(id)) globalThis[key].set(id, createSrv(config));
  return globalThis[key].get(id);
}

module.exports = { createSrv, sharedSrv };
