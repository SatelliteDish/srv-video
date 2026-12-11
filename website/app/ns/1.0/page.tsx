// This is the address in every feed, so it has to stay here, and has to work without any JavaScript.
import type { Metadata } from 'next';

import { Contents } from '../../../components/Contents.tsx';
import { Prose } from '../../../components/Prose.tsx';
import { specElements, specPages } from '../../../lib/markdown.ts';
import { NAMESPACE, REPOSITORY } from '../../../lib/site.ts';

export const metadata: Metadata = {
  title: 'The srv format, version 1.0',
  description: 'The XML namespace for srv feeds, and everything a host or client has to do to work with others.',
  alternates: { canonical: NAMESPACE },
};

export default function Format() {
  const pages = specPages();
  const entries = [
    { id: 'elements', title: 'Every element' },
    ...pages.map(({ id, title, sections }) => ({ id, title, inside: sections.filter(({ level }) => level === 3) })),
  ];
  // The overview says what all of this is, so it goes first, then a list to look things up in.
  const [overview, ...rest] = pages;
  const section = ({ id, label, title, html }: (typeof pages)[number]) => (
    <section key={id} aria-labelledby={id}>
      <p className="label">{label}</p>
      <h2 id={id}>{title}<a className="anchor" href={`#${id}`} aria-label={`Link to ${title}`}>#</a></h2>
      <Prose html={html} />
    </section>
  );
  return (
    <div className="columns format">
      <div className="sidebar"><Contents entries={[entries[1], entries[0], ...entries.slice(2)]} label="Contents" /></div>
      <main id="main">
        <h1>The srv format</h1>
        <dl className="facts">
          <div><dt>Namespace</dt><dd><code>{NAMESPACE}</code></dd></div>
          <div><dt>Version</dt><dd>1.0</dd></div>
          <div><dt>Status</dt><dd>Draft</dd></div>
          <div><dt>Source</dt><dd><a href={`${REPOSITORY}/tree/main/spec`}>spec/</a></dd></div>
        </dl>
        {section(overview)}
        <section aria-labelledby="elements">
          <p className="label">Reference</p>
          <h2 id="elements">Every element<a className="anchor" href="#elements" aria-label="Link to Every element">#</a></h2>
          <div className="prose">
            <p>These are all of the elements in the namespace. The rest of a feed is ordinary RSS.</p>
            <div className="scrolls" tabIndex={0} role="group" aria-label="Table">
              <table>
                <thead><tr><th>Element</th><th>Inside</th><th>Attributes</th></tr></thead>
                <tbody>
                  {specElements().map(({ name, inside, attributes, href }) => (
                    <tr key={name}>
                      <td><a href={href}><code>{name}</code></a></td>
                      <td>{inside.map((parent) => <code key={parent}>{parent}</code>)}</td>
                      <td>{attributes.map((attribute, i) => <span key={attribute}>{i > 0 && ', '}<code>{attribute}</code></span>)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </section>
        {rest.map(section)}
      </main>
    </div>
  );
}
