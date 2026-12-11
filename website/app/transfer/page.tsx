import type { Metadata } from 'next';

import { Contents } from '../../components/Contents.tsx';
import { Prose } from '../../components/Prose.tsx';
import { transferPage } from '../../lib/markdown.ts';

export const metadata: Metadata = { title: 'The transfer server', description: 'Passes encrypted messages between two of your own devices.', alternates: { canonical: '/transfer' } };

export default function Transfer() {
  const page = transferPage();
  return (
    <div className="columns">
      <div className="sidebar"><Contents entries={page.sections.filter(({ level }) => level === 2)} /></div>
      <main id="main">
        <h1>{page.title}</h1>
        <Prose html={page.html} />
      </main>
    </div>
  );
}
