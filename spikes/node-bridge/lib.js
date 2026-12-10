'use strict';
// WHATWG-shaped wrapper over the native addon. The native layer knows nothing about
// streams on the JS side; this file builds ReadableStreams on top of pull/try-write calls.
const native = require('./native.js');

const NULL_BODY = new Set([101, 103, 204, 205, 304]);
const MAX_CHUNK = 1 << 20; // keeps the Rust queue bound meaningful (4 x 1 MiB)
const YIELD_EVERY = 16 << 20;

function headerPairs(h) {
  if (!h) return [];
  if (typeof h.entries === 'function' || h[Symbol.iterator]) {
    const out = [];
    for (const [k, v] of h) out.push([k, String(v)]);
    return out;
  }
  return Object.entries(h).map(([k, v]) => [k, String(v)]);
}

async function pumpRequestBody(ex, body) {
  // destroyOnReturn:false matters for node:http requests: stopping early must not
  // kill the socket before the handler's response has been written.
  const it = typeof body.iterator === 'function' && body.readable !== undefined
    ? body.iterator({ destroyOnReturn: false })
    : body;
  // tryWrite's fast path has no real async hop, so with an in-memory source and a fast handler
  // this loop would run on microtasks alone and starve timers and I/O (measured: 1117 ms gap).
  let sinceYield = 0;
  try {
    for await (const chunk of it) {
      const u8 = chunk instanceof Uint8Array ? chunk : new Uint8Array(chunk);
      for (let off = 0; off < u8.length; off += MAX_CHUNK) {
        const part = u8.length <= MAX_CHUNK ? u8 : u8.subarray(off, off + MAX_CHUNK);
        let r = ex.tryWrite(part);
        while (r === 0) {
          if (!(await ex.writable())) { r = -1; break; }
          r = ex.tryWrite(part);
        }
        if (r < 0) return; // handler stopped reading; leaving the loop cancels the source
        sinceYield += part.length;
        if (sinceYield >= YIELD_EVERY) {
          sinceYield = 0;
          await new Promise(setImmediate);
        }
      }
    }
    ex.finishBody();
  } catch (e) {
    ex.abortBody(String((e && e.message) || e));
  }
}

function responseStream(ex, opts = {}) {
  let controller;
  let cancelled = false;
  const type = opts.defaultStream ? undefined : 'bytes';
  const stream = new ReadableStream({
    type,
    start(c) { controller = c; },
    async pull(c) {
      try {
        const buf = await ex.read();
        if (cancelled) return;
        if (buf === null) {
          c.close();
          // Spec: a pending BYOB read is only released by respond(0). Without this a
          // getReader({mode:'byob'}) consumer hangs forever on its last read (measured).
          if (c.byobRequest) c.byobRequest.respond(0);
        } else c.enqueue(buf);
      } catch (e) {
        if (!cancelled) c.error(e);
      }
    },
    cancel() { cancelled = true; ex.cancel(); },
  }, { highWaterMark: 0 });
  return {
    stream,
    abort(reason) {
      if (cancelled) return;
      cancelled = true;
      ex.cancel();
      try { controller.error(reason); } catch {}
    },
  };
}

// A pending native read() is a ref'd handle that keeps Node's loop alive (measured in t5), so a
// host needs a way to tear down open exchanges on shutdown. Lives in Rust as a parent cancellation
// token: a JS registry of WeakRefs was measured to add RSS growth per request (t7b).
const closeAll = () => native.cancelAll();

/** Low-level: {method,url,headers,body,signal} -> {status,headers,body:ReadableStream|null}. */
async function handle({ method = 'GET', url, headers, body = null, signal, defaultStream }) {
  const ex = native.startExchange(method, url, headerPairs(headers), body != null);
  if (body != null) pumpRequestBody(ex, body);
  let onAbort;
  let rs = null;
  if (signal) {
    if (signal.aborted) { ex.cancel(); throw signal.reason; }
    onAbort = () => { if (rs) rs.abort(signal.reason); else ex.cancel(); };
    signal.addEventListener('abort', onAbort, { once: true });
  }
  let head;
  try {
    head = await ex.response();
  } catch (e) {
    if (signal && signal.aborted) throw signal.reason;
    throw e;
  }
  if (NULL_BODY.has(head.status) || method === 'HEAD') {
    ex.cancel();
    return { status: head.status, headers: head.headers, body: null };
  }
  rs = responseStream(ex, { defaultStream });
  if (signal && signal.aborted) rs.abort(signal.reason);
  return { status: head.status, headers: head.headers, body: rs.stream };
}

/** srv.fetch(Request) -> Response: the shape a Next.js route handler returns. */
async function fetch(request) {
  const u = new URL(request.url);
  const r = await handle({
    method: request.method,
    url: u.pathname + u.search,
    headers: request.headers,
    body: request.body,
    signal: request.signal,
  });
  const headers = new Headers();
  for (const [k, v] of r.headers) headers.append(k, v);
  return new Response(r.body, { status: r.status, headers });
}

/** Same shape, but using napi-rs' built-in ReadableStream conversions in both directions. */
async function handleBuiltin({ method = 'GET', url, headers, body = null }) {
  if (body != null && typeof body.getReader !== 'function') body = ReadableStream.from(body);
  return native.fetchBuiltin(method, url, headerPairs(headers), body ?? undefined);
}

module.exports = { handle, fetch, handleBuiltin, closeAll, native };
