#!/usr/bin/env node
// A registry of the packages in a folder, for trying them as people will get them, before publishing:
//
//   local-registry.mjs FOLDER [PORT]
//   npm install --registry http://127.0.0.1:4873 @srv-video/cli
//
// Anything it doesn't have comes from npm. It can't be published to.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, readdirSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';

const [folder, port = '4873'] = process.argv.slice(2);
const address = `http://127.0.0.1:${port}`;

const packages = new Map();
for (const file of readdirSync(folder).filter((name) => name.endsWith('.tgz'))) {
  const path = join(folder, file);
  const manifest = JSON.parse(execFileSync('tar', ['xzOf', path, 'package/package.json'], { encoding: 'utf8' }));
  const bytes = readFileSync(path);
  const dist = { tarball: `${address}/-/${file}`, shasum: createHash('sha1').update(bytes).digest('hex'), integrity: `sha512-${createHash('sha512').update(bytes).digest('base64')}` };
  packages.set(manifest.name, { name: manifest.name, 'dist-tags': { latest: manifest.version }, versions: { [manifest.version]: { ...manifest, dist } }, time: { [manifest.version]: '2020-01-01T00:00:00.000Z' } });
}

createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, address).pathname);
  if (request.method !== 'GET') return response.writeHead(405).end();
  const file = /^\/-\/([\w.-]+\.tgz)$/.exec(path)?.[1];
  if (file) return createReadStream(join(folder, file)).on('error', () => response.writeHead(404).end()).pipe(response);
  const found = packages.get(path.slice(1));
  if (found) return response.setHeader('content-type', 'application/json').end(JSON.stringify(found));
  return response.writeHead(302, { location: `https://registry.npmjs.org${request.url}` }).end();
}).listen(Number(port), '127.0.0.1', () => console.log(`${packages.size} packages at ${address}`));
