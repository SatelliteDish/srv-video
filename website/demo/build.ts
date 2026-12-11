// Makes the embedded examples, from the examples' own files. They're only files here, with nowhere to run
// a server, so a few small stand-ins take the place of what each gets from one. See demo/next.
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

import { build, type Plugin } from 'esbuild';

const here = import.meta.dirname;
const site = resolve(here, '..');
const examples = join(site, 'content/examples');
const out = join(site, 'public/demo');

rmSync(out, { recursive: true, force: true });

// ---- The Next.js example

const standIns: Plugin = {
  name: 'stand-ins',
  setup(b) {
    b.onResolve({ filter: /^next\/(link|navigation)$/ }, ({ path }) => ({ path: join(here, `next/${path.slice('next/'.length)}.tsx`) }));
    b.onResolve({ filter: /\/lib\/srv$/ }, () => ({ path: join(here, 'next/srv.ts') }));
    b.onResolve({ filter: /^example\// }, ({ path }) => ({ path: join(examples, 'next', path.slice('example/'.length)) }));
  },
};

await build({
  entryPoints: [join(here, 'next/main.tsx')],
  outfile: join(out, 'next/main.js'),
  bundle: true,
  format: 'esm',
  minify: true,
  target: 'es2022',
  jsx: 'automatic',
  loader: { '.js': 'jsx' },
  define: { 'process.env.NODE_ENV': '"production"' },
  nodePaths: [join(site, 'node_modules')],
  plugins: [standIns],
  logLevel: 'warning',
});
cpSync(join(here, 'next/index.html'), join(out, 'next/index.html'));

// ---- The Express example, which is one page

mkdirSync(join(out, 'express'), { recursive: true });
const page = readFileSync(join(examples, 'express/public/index.html'), 'utf8');
const start = '<script type="module">';
if (page.split(start).length !== 2) throw new Error("The Express example's page has changed, so demo/build.ts doesn't know where to put its stand-in");
const standIn = readFileSync(join(here, 'express.js'), 'utf8');
writeFileSync(join(out, 'express/index.html'), page.replace(start, () => `<script>\n${standIn}</script>\n  ${start}`));
console.log('Made the embedded examples');
