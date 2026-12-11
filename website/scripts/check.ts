// Looks over the built site: every link in every page has to lead somewhere, including to a heading.
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';

import { NAMESPACE, SITE } from '../lib/site.ts';
import { find } from './serve.ts';

const out = join(import.meta.dirname, '../out');
const problems: string[] = [];

const pages = readdirSync(out, { recursive: true, encoding: 'utf8' }).filter((f) => f.endsWith('.html') && !f.startsWith('demo') && !f.startsWith('_next') && f !== '404.html' && f !== '_not-found.html');
const cache = new Map<string, { html: string; ids: Set<string> }>();
const read = (file: string) => {
  let page = cache.get(file);
  if (!page) {
    const html = readFileSync(file, 'utf8').replace(/<script\b[^>]*>[\s\S]*?<\/script>/g, '');
    const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id);
    for (const id of ids) if (ids.indexOf(id) !== ids.lastIndexOf(id)) problems.push(`${relative(out, file)} has more than one "${id}"`);
    page = { html, ids: new Set(ids) };
    cache.set(file, page);
  }
  return page;
};

let links = 0;
for (const name of pages) {
  const address = name === 'index.html' ? '/' : `/${name.slice(0, -5)}`;
  const { html } = read(join(out, name));
  if (!/<h1[\s>]/.test(html)) problems.push(`${address} has no heading`);
  for (const [, , href] of html.matchAll(/\s(href|src)="([^"]*)"/g)) {
    const url = new URL(href.replaceAll('&amp;', '&'), SITE + address);
    if (url.origin !== SITE) continue;
    links++;
    const found = find(url.pathname);
    if (found.status !== 200) problems.push(`${address} links to ${href}, which is ${found.status === 301 ? 'moved' : 'missing'}`);
    else if (url.hash && !read(found.file).ids.has(decodeURIComponent(url.hash.slice(1)))) problems.push(`${address} links to ${href}, and there's no such heading`);
  }
}

const namespace = find(new URL(NAMESPACE).pathname);
if (namespace.status !== 200 || namespace.type !== 'text/html' || !read(namespace.file).html.includes('RSAKeyValue')) problems.push(`${NAMESPACE} doesn't have the format at it`);

if (problems.length) {
  console.error([...new Set(problems)].join('\n'));
  process.exit(1);
}
console.log(`Checked ${links} links in ${pages.length} pages`);
