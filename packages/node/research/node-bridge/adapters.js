'use strict';
const { Readable } = require('node:stream');
const srv = require('./lib');

const pairs = (raw) => { const o = []; for (let i = 0; i < raw.length; i += 2) o.push([raw[i], raw[i + 1]]); return o; };

function flatten(headers) {
  const out = [];
  for (const [k, v] of headers) out.push(k, v);
  return out;
}

const waitDrain = (res) => new Promise((resolve) => {
  const done = () => { res.off('drain', done); res.off('close', done); resolve(); };
  res.once('drain', done);
  res.once('close', done);
});

/** Writes a WHATWG body to a node response honouring res.write() backpressure. */
async function writeBody(res, body) {
  if (!body) return res.end();
  const reader = body.getReader();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (res.destroyed) { await reader.cancel(); return; }
      if (!res.write(value)) await waitDrain(res);
    }
    res.end();
  } catch (e) {
    res.destroy(e);
  }
}

/** `app.use('/video', srvExpress())`. Direct path: no Request/Response objects involved. */
function srvExpress() {
  return async function srvMiddleware(req, res, next) {
    const ac = new AbortController();
    res.once('close', () => { if (!res.writableFinished) ac.abort(new Error('client disconnected')); });
    const hasBody = req.method !== 'GET' && req.method !== 'HEAD';
    try {
      const r = await srv.handle({
        method: req.method,
        url: req.url, // Express strips the mount path from req.url
        headers: pairs(req.rawHeaders),
        body: hasBody ? req : null,
        signal: ac.signal,
      });
      res.writeHead(r.status, flatten(r.headers));
      await writeBody(res, r.body);
    } catch (e) {
      if (ac.signal.aborted) return;
      if (!res.headersSent) next(e); else res.destroy(e);
    }
  };
}

/** Next.js app-router shape: `export async function GET(request) { return srv.fetch(request) }`. */
async function routeHandler(request) {
  return srv.fetch(request);
}

/** node:http -> Request -> handler -> Response -> node:http, roughly what a framework does. */
function serveFetch(handler, stripPrefix = '') {
  return async function (req, res, next) {
    const ac = new AbortController();
    res.once('close', () => { if (!res.writableFinished) ac.abort(new Error('client disconnected')); });
    const hasBody = req.method !== 'GET' && req.method !== 'HEAD';
    const path = req.originalUrl.slice(stripPrefix.length) || '/';
    try {
      const request = new Request(`http://${req.headers.host}${path}`, {
        method: req.method,
        headers: pairs(req.rawHeaders),
        body: hasBody ? Readable.toWeb(req) : undefined,
        duplex: hasBody ? 'half' : undefined,
        signal: ac.signal,
      });
      const response = await handler(request);
      const headers = [];
      response.headers.forEach((v, k) => headers.push(k, v));
      res.writeHead(response.status, headers);
      await writeBody(res, response.body);
    } catch (e) {
      if (ac.signal.aborted) return;
      if (!res.headersSent) next(e); else res.destroy(e);
    }
  };
}

module.exports = { srvExpress, routeHandler, serveFetch };
