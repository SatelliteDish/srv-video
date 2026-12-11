import type { Metadata } from 'next';

import { Contents } from '../../../components/Contents.tsx';
import { NavLink } from '../../../components/NavLink.tsx';
import { Prose } from '../../../components/Prose.tsx';
import { docPage, docPages, docTitle } from '../../../lib/markdown.ts';
import { DOCS, docUrl } from '../../../lib/nav.ts';

interface Props { params: Promise<{ page?: string[] }> }

export const dynamicParams = false;
export const generateStaticParams = () => docPages.map((page) => ({ page: page === 'README' ? [] : page.split('/') }));

const nameOf = async ({ params }: Props) => (await params).page?.join('/') ?? 'README';

export async function generateMetadata(props: Props): Promise<Metadata> {
  const name = await nameOf(props);
  const { title, description } = docPage(name);
  return { title, description, alternates: { canonical: docUrl(name) } };
}

export default async function DocPage(props: Props) {
  const name = await nameOf(props);
  const page = docPage(name);
  const at = docPages.indexOf(name);
  const [before, after] = [docPages[at - 1], docPages[at + 1]];
  const menu = DOCS.map(({ title, pages }) => (
    <section key={title}>
      <p className="label">{title}</p>
      <ul>{pages.map((p) => <li key={p}><NavLink href={docUrl(p)} exact>{docTitle(p)}</NavLink></li>)}</ul>
    </section>
  ));
  return (
    <div className="columns">
      <nav className="sidebar" aria-label="Docs">{menu}</nav>
      <details className="sidebar-small"><summary>All of the docs</summary><nav aria-label="Docs">{menu}</nav></details>
      <main id="main">
        <h1>{page.title}</h1>
        <Prose html={page.html} />
        <nav className="onward" aria-label="Next and previous">
          {before ? <a href={docUrl(before)}><span>Previous</span>{docTitle(before)}</a> : <span />}
          {after && <a href={docUrl(after)} className="after"><span>Next</span>{docTitle(after)}</a>}
        </nav>
      </main>
      <aside className="aside">
        {page.sections.length > 1 && <Contents entries={page.sections.filter(({ level }) => level === 2)} />}
      </aside>
    </div>
  );
}
