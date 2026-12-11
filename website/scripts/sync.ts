// Copies what this site shows from the rest of the repository into content/.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const site = resolve(import.meta.dirname, '..');
const repo = resolve(site, '..');
const content = join(site, 'content');

const COPIED: Record<string, string> = {
  'for-users': 'docs',
  spec: 'spec',
  'packages/node/examples/next/app': 'examples/next/app',
  'packages/node/examples/next/components': 'examples/next/components',
  'packages/node/examples/next/lib': 'examples/next/lib',
  'packages/node/examples/express/public': 'examples/express/public',
  'packages/node/examples/express/server.js': 'examples/express/server.js',
};

for (const from of Object.keys(COPIED)) {
  if (!existsSync(join(repo, from))) {
    throw new Error(`${join(repo, from)} isn't there, so it has moved. Change it in scripts/sync.ts`);
  }
}
rmSync(content, { recursive: true, force: true });
for (const [from, to] of Object.entries(COPIED)) {
  mkdirSync(dirname(join(content, to)), { recursive: true });
  cpSync(join(repo, from), join(content, to), { recursive: true });
}

// So that links to pages that aren't on this site can go to GitHub, and only if they're really there.
const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '*.md', 'LICENSE'], { cwd: repo, encoding: 'utf8' }).split('\0').filter(Boolean);
writeFileSync(join(content, 'repository.json'), JSON.stringify(files, null, 2));
console.log(`Copied the docs, the format and the examples from ${repo}`);
