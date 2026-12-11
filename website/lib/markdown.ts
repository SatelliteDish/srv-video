// Turns srv's docs into HTML, when the site is built. A link that doesn't lead anywhere is an error, so
// the site can't be built with one.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join, posix } from 'node:path';

import type { Element, ElementContent, Root as HtmlRoot, RootContent } from 'hast';
import type { Blockquote, Heading, PhrasingContent, Root, Table } from 'mdast';
import rehypeStringify from 'rehype-stringify';
import remarkGfm from 'remark-gfm';
import remarkParse from 'remark-parse';
import remarkRehype from 'remark-rehype';
import { createHighlighter } from 'shiki';
import { unified } from 'unified';
import { SKIP, visit, type VisitorResult } from 'unist-util-visit';

import { DOCS, SPEC, docUrl } from './nav.ts';
import { drawSequence } from './sequence.ts';
import { REPOSITORY } from './site.ts';

const ROOT = process.cwd();
const CONTENT = join(ROOT, 'content');

export interface Section { id: string; title: string; level: number }
export interface Page { title: string; html: string; sections: Section[]; description: string }

// ---- What there is to link to

/** A page that can be linked to. `file` is where it is in srv's repository. */
interface Source { file: string; path: string; url: string; prefix: string; tree: Root; headings: Map<Heading, string>; title: string }

const parser = unified().use(remarkParse).use(remarkGfm);

export const textOf = (node: { value?: string; children?: unknown[] } | object): string => {
  const { value, children } = node as { value?: string; children?: object[] };
  return value ?? children?.map(textOf).join('') ?? '';
};

/** What GitHub calls a heading, so that links work the same there. */
export const slug = (text: string): string => text.trim().toLowerCase().replace(/[^\p{L}\p{N}\-_ ]/gu, '').replaceAll(' ', '-');

/**
 * `[[page#heading|words]]` is how the docs link to each other. They're changed before anything else, as
 * the `|` would otherwise end a table's cell.
 */
function wikiLinks(markdown: string): string {
  let fence = false;
  return markdown.split('\n').map((line) => {
    if (/^\s*```/.test(line)) fence = !fence;
    if (fence) return line;
    return line.replace(/\[\[([^\]|\\#]*)(?:#([^\]|\\]+))?(?:\\?\|([^\]]+))?\]\]/g, (_, page: string, heading?: string, words?: string) => {
      const target = `wiki:${encodeURIComponent(page)}${heading ? `#${encodeURIComponent(slug(heading))}` : ''}`;
      return `[${words ?? heading ?? page}](${target})`;
    });
  }).join('\n');
}

function load(file: string, path: string, url: string, prefix: string): Source {
  const tree = parser.parse(wikiLinks(readFileSync(path, 'utf8')));
  const headings = new Map<Heading, string>();
  const used = new Map<string, number>();
  let title = '';
  visit(tree, 'heading', (heading) => {
    if (heading.depth === 1) { title ||= textOf(heading); return; }
    const base = slug(textOf(heading));
    const times = used.get(base) ?? 0;
    used.set(base, times + 1);
    headings.set(heading, times ? `${base}-${times}` : base);
  });
  return { file, path, url, prefix, tree, headings, title };
}

const listed = DOCS.flatMap(({ pages }) => pages);

const sources = (() => {
  if (!existsSync(CONTENT)) throw new Error("There's no content to show. Run: pnpm prepare-content");
  const there = readdirSync(join(CONTENT, 'docs'), { recursive: true, encoding: 'utf8' }).filter((f) => f.endsWith('.md')).map((f) => f.slice(0, -3));
  const specs = readdirSync(join(CONTENT, 'spec')).filter((f) => f.endsWith('.md')).map((f) => f.slice(0, -3));
  const same = (what: string, have: string[], want: string[]) => {
    const wrong = [...have.filter((f) => !want.includes(f)), ...want.filter((f) => !have.includes(f))];
    if (wrong.length) throw new Error(`lib/nav.ts doesn't match ${what}: ${wrong.join(', ')}`);
  };
  same('for-users/', there, listed);
  same('spec/', specs, SPEC.map(({ file }) => file));
  return [
    ...listed.map((page) => load(`for-users/${page}.md`, join(CONTENT, 'docs', `${page}.md`), docUrl(page), '')),
    ...SPEC.map(({ file, id }) => load(`spec/${file}.md`, join(CONTENT, 'spec', `${file}.md`), `/ns/1.0#${id}`, id)),
    // This site's own.
    load('website/app/transfer/protocol.md', join(ROOT, 'app/transfer/protocol.md'), '/transfer', ''),
  ];
})();

const repository: string[] = JSON.parse(readFileSync(join(CONTENT, 'repository.json'), 'utf8')) as string[];

function findFile(from: Source, page: string): string {
  if (page === '') return from.file;
  // The same choice as Obsidian: a whole path, or else a name.
  const matches = page.includes('/') || page === page.toUpperCase()
    ? repository.filter((f) => f === `${page}.md`)
    : repository.filter((f) => f.endsWith(`/${page}.md`) && f.startsWith('for-users/'));
  if (matches.length !== 1) throw new Error(`${from.file} links to [[${page}]], which is ${matches.length ? 'more than one page' : 'nowhere'}`);
  return matches[0];
}

/** Where a link in `from` really goes on this site. */
function resolveLink(from: Source, href: string): string {
  if (/^https?:\/\//.test(href)) return href;
  // To somewhere else on this site, which scripts/check.ts looks for once it's built.
  if (href.startsWith('/')) return href;
  const [target, anchor = ''] = href.split('#').map(decodeURIComponent);
  const file = target.startsWith('wiki:') ? findFile(from, target.slice(5)) : target === '' ? from.file : posix.normalize(posix.join(posix.dirname(from.file), target));
  const to = sources.find((s) => s.file === file);
  if (!to) {
    if (!repository.includes(file)) throw new Error(`${from.file} links to ${href}, and there's no ${file}`);
    return `${REPOSITORY}/blob/main/${file}${anchor ? `#${anchor}` : ''}`;
  }
  if (!anchor) return to.url;
  if (![...to.headings.values()].includes(anchor)) throw new Error(`${from.file} links to ${href}, and ${file} has no heading called that`);
  return to.prefix ? `/ns/1.0#${to.prefix}-${anchor}` : `${to === from ? '' : to.url}#${anchor}`;
}

// ---- How it looks

const LANGUAGES = ['bash', 'css', 'csv', 'html', 'javascript', 'json', 'jsx', 'text', 'tsx', 'typescript', 'xml'] as const;
const highlighter = await createHighlighter({ themes: ['github-light-high-contrast', 'github-dark-high-contrast'], langs: LANGUAGES.filter((l) => l !== 'text') });

/** Code with colours for both light and dark, as CSS variables. */
export function highlight(code: string, language: string | null | undefined): string {
  const lang = ({ ts: 'typescript', js: 'javascript', sh: 'bash', yml: 'yaml' } as Record<string, string>)[language ?? ''] ?? language ?? 'text';
  if (!(LANGUAGES as readonly string[]).includes(lang)) throw new Error(`Code in "${lang}" can't be coloured. Add it to lib/markdown.ts`);
  return highlighter.codeToHtml(code.replace(/\n$/, ''), {
    lang, themes: { light: 'github-light-high-contrast', dark: 'github-dark-high-contrast' }, defaultColor: false,
  });
}

const CALLOUTS: Record<string, string> = { NOTE: 'Note', TIP: 'Tip', IMPORTANT: 'Important', WARNING: 'Warning', CAUTION: 'Caution' };

/** A quote starting with `[!NOTE]` is a note. */
function callout(quote: Blockquote): void {
  const first = quote.children[0];
  const text = first?.type === 'paragraph' ? first.children[0] : undefined;
  if (first?.type !== 'paragraph' || text?.type !== 'text') return;
  const match = /^\[!(\w+)\][ \t]*\n?/.exec(text.value);
  if (!match) return;
  const name = CALLOUTS[match[1]];
  if (!name) throw new Error(`There's no kind of note called ${match[1]}`);
  text.value = text.value.slice(match[0].length);
  if (!text.value) first.children.shift();
  if (!first.children.length) quote.children.shift();
  const label = { type: 'paragraph' as const, children: [{ type: 'text' as const, value: name }] as PhrasingContent[], data: { hProperties: { className: ['callout-name'] } } };
  quote.children.unshift(label);
  quote.data = { hName: 'aside', hProperties: { className: ['callout', match[1].toLowerCase()] } };
}

/** @param deeper how many levels further down to put headings, for pages that are part of another. */
function render(source: Source, deeper: number): Page {
  const tree = structuredClone(source.tree);
  const ids = [...source.headings.values()];
  const sections: Section[] = [];
  let description = '';

  let heading = 0;
  visit(tree, (node, index, parent) => {
    if (node.type === 'heading') {
      if (node.depth === 1) { parent!.children.splice(index!, 1); return [SKIP, index!]; }
      const id = (source.prefix ? `${source.prefix}-` : '') + ids[heading++];
      sections.push({ id, title: textOf(node), level: node.depth + deeper });
      node.depth = Math.min(6, node.depth + deeper) as Heading['depth'];
      node.data = { hProperties: { id } };
    } else if (node.type === 'link') {
      node.url = resolveLink(source, node.url);
    } else if (node.type === 'blockquote') {
      callout(node);
    } else if (node.type === 'paragraph' && !description && parent?.type === 'root') {
      description = textOf(node).replace(/\s+/g, ' ');
    }
    return undefined;
  });

  const html = unified()
    .use(remarkRehype, { allowDangerousHtml: true })
    .use(() => (root: HtmlRoot) => { visit(root, 'element', finish); })
    .use(rehypeStringify, { allowDangerousHtml: true });
  return { title: source.title, html: html.stringify(html.runSync(tree) as HtmlRoot), sections, description };
}

const raw = (value: string) => ({ type: 'raw', value }) as unknown as RootContent & ElementContent;
const element = (tagName: string, properties: Element['properties'], children: ElementContent[]): Element => ({ type: 'element', tagName, properties, children });

function finish(node: Element, index: number | undefined, parent: HtmlRoot | Element | undefined): VisitorResult {
  if (!parent || index === undefined) return undefined;
  const replace = (by: Element | ReturnType<typeof raw>) => { parent.children[index] = by; return [SKIP, index + 1] as VisitorResult; };
  if (node.tagName === 'pre') {
    const code = node.children[0] as Element;
    const language = (code.properties.className as string[] | undefined)?.[0]?.slice('language-'.length);
    if (language === 'mermaid') return replace(raw(`<div class="scrolls" tabindex="0" role="group" aria-label="Diagram">${drawSequence(textOf(code))}</div>`));
    return replace(raw(highlight(textOf(code), language)));
  }
  if (node.tagName === 'table') return replace(element('div', { className: ['scrolls'], tabIndex: 0, role: 'group', ariaLabel: 'Table' }, [node]));
  if (/^h[2-6]$/.test(node.tagName) && node.properties.id) {
    node.children.push(element('a', { className: ['anchor'], href: `#${String(node.properties.id)}`, ariaLabel: `Link to ${textOf(node)}` }, [{ type: 'text', value: '#' }]));
  }
  return undefined;
}

// ---- Pages

const find = (file: string) => {
  const source = sources.find((s) => s.file === file);
  if (!source) throw new Error(`There's no page for ${file}`);
  return source;
};

export const docPages = listed;
export const docPage = (page: string): Page => render(find(`for-users/${page}.md`), 0);
export const docTitle = (page: string): string => find(`for-users/${page}.md`).title;
export const transferPage = (): Page => render(find('website/app/transfer/protocol.md'), 0);
export const specPages = (): (Page & { id: string; label: string })[] =>
  SPEC.map(({ file, id, label, title }) => {
    const page = render(find(`spec/${file}.md`), 1);
    return { ...page, title: title ?? page.title, id, label };
  });

// ---- Every element of the format

export interface SpecElement { name: string; inside: string[]; attributes: string[]; href: string }

/** Those the format explains in words instead of in a table, and where. */
const EXPLAINED: Record<string, string> = {
  'srv:source': 'feeds-sources', 'srv:RSAKeyValue': 'accounts-in-a-feed', 'srv:Modulus': 'accounts-in-a-feed', 'srv:Exponent': 'accounts-in-a-feed',
};

/** The elements in srv's namespace, from the format's own example of a feed with everything in it. */
export function specElements(): SpecElement[] {
  const feeds = find('spec/Feeds.md');
  // Where each is explained: the heading above the table it's in.
  const explained = new Map(Object.entries(EXPLAINED));
  let id = '';
  for (const node of feeds.tree.children) {
    if (node.type === 'heading') id = feeds.headings.get(node) ?? '';
    if (node.type !== 'table') continue;
    for (const row of (node as Table).children.slice(1)) {
      for (const name of textOf(row.children[0]).matchAll(/srv:\w+/g)) if (!explained.has(name[0])) explained.set(name[0], `feeds-${id}`);
    }
  }

  const elements = new Map<string, SpecElement>();
  visit(feeds.tree, 'code', ({ lang, value }) => {
    if (lang !== 'xml') return;
    const open: string[] = [];
    for (const [, close, name, attributes, empty] of value.matchAll(/<(\/?)([\w:]+)([^<>]*?)(\/?)>/g)) {
      if (close) { open.pop(); continue; }
      if (name.startsWith('srv:')) {
        const href = explained.get(name);
        if (!href) throw new Error(`${name} is in an example feed, but the format doesn't explain it`);
        const known = elements.get(name) ?? { name, inside: [], attributes: [], href: `#${href}` };
        const add = (list: string[], item: string | undefined) => { if (item && !list.includes(item)) list.push(item); };
        add(known.inside, open.at(-1));
        for (const [, attribute] of attributes.matchAll(/(\w+)=/g)) add(known.attributes, attribute);
        elements.set(name, known);
      }
      if (!empty) open.push(name);
    }
  });
  const missing = [...explained.keys()].filter((name) => !elements.has(name));
  if (missing.length) throw new Error(`The format explains ${missing.join(', ')}, but no example feed has them`);
  return [...elements.values()];
}
