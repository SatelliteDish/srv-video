#!/usr/bin/env node
// An Express app with srv mounted at /video, beside its own routes. Takes its settings from the
// environment, so the conformance suite can test it: see `srv-conformance --daemon-bin`.
const express = require('express');
const { createSrv } = require('..');

const srv = createSrv({
  publicUrl: process.env.SRV_PUBLIC_URL,
  dataDir: process.env.SRV_DATA_DIR,
  admins: JSON.parse(process.env.SRV_ADMINS),
  transcoding: process.env.SRV_TRANSCODE__ENABLED === 'true',
});

const app = express();
app.get('/', (req, res) => res.send('My own site'));
// Before any body parser, as uploads have to reach it untouched.
app.use('/video', srv.express());
const server = app.listen(Number(process.env.SRV_SERVER__PORT), '127.0.0.1');

process.on('SIGTERM', () => {
  srv.close();
  server.close(() => process.exit(0));
});
