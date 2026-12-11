#!/usr/bin/env node
// Packs the npm packages that have programs in them, for a release. Each is one package that people
// install, and one more for each kind of computer, with what was built for it.
//
//   npm.mjs cli ARCHIVES OUT     from srv-VERSION-TARGET.tar.gz and .zip
//   npm.mjs node ADDONS OUT      from srv_node.PLATFORM.node, with native.js beside them
//
// The others are packed by `pnpm pack`. Nothing here publishes anything.
import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const [kind, from, out] = process.argv.slice(2);

const fail = (message) => {
  console.error(message);
  process.exit(1);
};
if (!['cli', 'node'].includes(kind) || !from || !out) fail('Usage: npm.mjs cli|node FROM OUT');

/** Rust's name for a kind of computer, and npm's. The order is the order they're published in. */
const CLI = {
  'x86_64-unknown-linux-musl': { os: 'linux', cpu: 'x64' },
  'aarch64-unknown-linux-musl': { os: 'linux', cpu: 'arm64' },
  'x86_64-apple-darwin': { os: 'darwin', cpu: 'x64' },
  'aarch64-apple-darwin': { os: 'darwin', cpu: 'arm64' },
  'x86_64-pc-windows-msvc': { os: 'win32', cpu: 'x64' },
};
/** What napi calls each, which is what native.js looks for. */
const NODE = {
  'linux-x64-gnu': { os: 'linux', cpu: 'x64', libc: 'glibc' },
  'linux-arm64-gnu': { os: 'linux', cpu: 'arm64', libc: 'glibc' },
  'linux-x64-musl': { os: 'linux', cpu: 'x64', libc: 'musl' },
  'linux-arm64-musl': { os: 'linux', cpu: 'arm64', libc: 'musl' },
  'darwin-x64': { os: 'darwin', cpu: 'x64' },
  'darwin-arm64': { os: 'darwin', cpu: 'arm64' },
  'win32-x64-msvc': { os: 'win32', cpu: 'x64' },
};

const source = join(root, 'packages', kind);
const manifest = JSON.parse(readFileSync(join(source, 'package.json'), 'utf8'));
const { version, license, repository, engines } = manifest;
const work = mkdtempSync(join(tmpdir(), 'srv-npm-'));
mkdirSync(out, { recursive: true });

/** Packs a folder, once it has a package.json and everything else that goes with one. */
function pack(folder, contents) {
  writeFileSync(join(folder, 'package.json'), `${JSON.stringify(contents, null, 2)}\n`);
  copyFileSync(join(root, 'LICENSE'), join(folder, 'LICENSE'));
  const [{ filename, size }] = JSON.parse(execFileSync('npm', ['pack', folder, '--json', '--ignore-scripts', '--pack-destination', resolve(out)], { encoding: 'utf8', shell: process.platform === 'win32' }));
  console.log(`${filename} ${(size / 1048576).toFixed(1)} MiB`);
}

const optional = {};
/** A package for one kind of computer. `fill` puts what it needs in a folder, and lists it. */
function platform(suffix, { os, cpu, libc }, what, fill) {
  const name = `${manifest.name}-${suffix}`;
  const folder = join(work, suffix);
  mkdirSync(folder);
  const files = fill(folder);
  writeFileSync(join(folder, 'README.md'), `# ${name}\n\n${what} for ${os} on ${cpu}${libc ? `, with ${libc}` : ''}. This comes with [${manifest.name}](https://www.npmjs.com/package/${manifest.name}), so install that instead.\n`);
  pack(folder, { name, version, description: `${what} for ${os} on ${cpu}`, license, repository, engines, os: [os], cpu: [cpu], ...(libc ? { libc: [libc] } : {}), ...(kind === 'node' ? { main: files[0] } : {}), files });
  optional[name] = version;
}

if (kind === 'cli') {
  for (const [target, where] of Object.entries(CLI)) {
    const windows = where.os === 'win32';
    const archive = resolve(from, `srv-${version}-${target}.${windows ? 'zip' : 'tar.gz'}`);
    if (!existsSync(archive)) fail(`There's no ${archive}`);
    const unpacked = join(work, target);
    mkdirSync(unpacked);
    execFileSync(windows ? 'unzip' : 'tar', windows ? ['-q', archive, '-d', unpacked] : ['xzf', archive, '-C', unpacked]);
    platform(`${where.os}-${where.cpu}`, where, "srv's command line tools", (folder) =>
      Object.keys(manifest.bin).map((program) => {
        const file = program + (windows ? '.exe' : '');
        copyFileSync(join(unpacked, `srv-${version}-${target}`, file), join(folder, file));
        chmodSync(join(folder, file), 0o755);
        return file;
      }));
  }
} else {
  for (const [name, where] of Object.entries(NODE)) {
    const file = `srv_node.${name}.node`;
    if (!existsSync(join(from, file))) fail(`There's no ${join(from, file)}`);
    platform(name, where, "srv's addon for Node.js", (folder) => {
      copyFileSync(join(from, file), join(folder, file));
      return [file];
    });
  }
}

// What people install, without what only matters in the repo.
const folder = join(work, 'main');
mkdirSync(folder);
const { scripts: _scripts, devDependencies: _dev, files, ...rest } = manifest;
const kept = files.filter((file) => !file.includes('*'));
for (const file of [...kept, 'README.md']) cpSync(file === 'native.js' ? join(from, file) : join(source, file), join(folder, file), { recursive: true });
pack(folder, { ...rest, files: kept, optionalDependencies: optional });
