#!/usr/bin/env node
'use strict';
// An ordinary Express site with video added to it: its own pages, its own JSON API, and srv under
// /video. From srv-node, with `npm install && npm run build:debug` done first:
//
//   ../../examples/seed.sh                # something to watch
//   node examples/express/server.js      # http://127.0.0.1:3000
//
// The settings are SRV_PUBLIC_URL, SRV_DATA_DIR, SRV_SERVER__PORT, SRV_ADMINS and
// SRV_TRANSCODE__ENABLED, and all have defaults. It's also what `srv-conformance --daemon-bin` tests
// in CI, which sets them itself.
const path = require('node:path');
const express = require('express');
const { createSrv } = require('../..'); // in your own app: require('@srv-video/node')

const port = Number(process.env.SRV_SERVER__PORT || 3000);
const srv = createSrv({
  // Where viewers reach it. The path has to be the one it's mounted under below.
  publicUrl: process.env.SRV_PUBLIC_URL || `http://127.0.0.1:${port}/video`,
  dataDir: process.env.SRV_DATA_DIR || 'srv-data',
  // Fingerprints of accounts that can manage it from the srv apps. `srv-host account` shows yours.
  admins: JSON.parse(process.env.SRV_ADMINS || '[]'),
  transcoding: process.env.SRV_TRANSCODE__ENABLED !== 'false',
});

const app = express();
app.disable('x-powered-by');

// One line for each request. Not the query, as srv's links can have someone's access token in them.
app.use((req, res, next) => {
  const start = Date.now();
  const { pathname } = new URL(req.originalUrl, 'http://localhost');
  res.on('close', () => console.log(`${req.method} ${pathname} ${res.statusCode} ${Date.now() - start}ms${res.writableFinished ? '' : ' (left early)'}`));
  next();
});

// Before any body parser, as uploads have to reach it untouched. The same goes for compression.
app.use('/video', srv.express());

// ---- The rest of the site ----

app.use(express.json({ limit: '10kb' }));
app.use(express.static(path.join(__dirname, 'public')));

// Stands in for whatever your site already does. These are gone when it restarts.
const notes = [];
app.get('/api/notes', (req, res) => res.json(notes));
app.post('/api/notes', (req, res) => {
  const text = typeof req.body?.text === 'string' ? req.body.text.trim() : '';
  if (!text || text.length > 280) return res.status(400).json({ error: 'A note needs between 1 and 280 characters' });
  notes.unshift({ text, at: new Date().toISOString() });
  notes.length = Math.min(notes.length, 50);
  return res.status(201).json(notes[0]);
});

app.use((req, res) => res.status(404).json({ error: 'Not found' }));

// Four arguments is how Express knows this is for errors.
app.use((error, req, res, next) => {
  const status = error.status >= 400 && error.status < 500 ? error.status : 500;
  if (status === 500) console.error(error);
  if (res.headersSent) return next(error);
  return res.status(status).json({ error: status === 500 ? 'Something went wrong' : error.message });
});

const server = app.listen(port, '127.0.0.1', (error) => {
  if (error) {
    console.error(`Couldn't listen on port ${port}: ${error.message}`);
    srv.close();
    process.exitCode = 1;
    return;
  }
  console.log(`Listening on http://127.0.0.1:${port}`);
});

// Ctrl-C, or a service manager or container asking. Node can't exit until srv is closed.
let stopping = false;
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    if (stopping) process.exit(1); // asked twice
    stopping = true;
    srv.close();
    server.close(() => process.exit(0));
    server.closeIdleConnections();
    // A viewer can hold a connection open for as long as they like.
    setTimeout(() => server.closeAllConnections(), 5000).unref();
  });
}
