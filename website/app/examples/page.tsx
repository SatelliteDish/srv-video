import { readFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import type { Metadata } from 'next';

import { PlayerDemo, ViewerDemo } from '../../components/Playground.tsx';
import { Source } from '../../components/Source.tsx';
import { highlight } from '../../lib/markdown.ts';
import { REPOSITORY } from '../../lib/site.ts';

export const metadata: Metadata = { title: 'Examples', description: 'Real sites showing srv videos, with their source.', alternates: { canonical: '/examples' } };

const files = (example: string, names: string[]) => names.map((name) => ({
  name,
  html: highlight(readFileSync(join(process.cwd(), 'content/examples', example, name), 'utf8'), ({ '.js': 'jsx', '.css': 'css', '.html': 'html' })[extname(name)]),
}));

const NEXT = ['app/page.js', 'app/videos/page.js', 'app/watch/[id]/page.js', 'components/Browse.js', 'components/Watch.js', 'components/Recent.js', 'lib/srv.js', 'app/site.css'];

const Frame = ({ src, title }: { src: string; title: string }) => (
  <figure className="frame">
    <iframe src={src} title={title} loading="lazy" allow="fullscreen; autoplay" />
    <figcaption><a href={src}>Open it by itself</a></figcaption>
  </figure>
);

export default function Examples() {
  return (
    <main id="main" className="examples">
      <header>
        <h1>Examples</h1>
        <p>All of these play the same feed, from a host made with <a href={`${REPOSITORY}/blob/main/packages/cdk/README.md`}><code>@srv-video/cdk</code></a>.</p>
      </header>

      <section aria-labelledby="next">
        <h2 id="next">A creator’s site, with Next.js</h2>
        <p>A page for each video, with the whole feed to look through. Its player and grid are from <a href={`${REPOSITORY}/blob/main/packages/react/README.md`}><code>@srv-video/react</code></a>.</p>
        <Frame src="/demo/next/index.html" title="The Next.js example, running" />
        <p className="quiet">
          These are the example’s real pages and styles. One thing is different here: in the example, the host runs inside the Next.js app, in{' '}
          <code>lib/srv.js</code>. This site is only files, so its copy gets the same feed from a host somewhere else, and draws the pages in your browser.
        </p>
        <Source files={files('next', NEXT)} label="The example's files" />
        <p><a href={`${REPOSITORY}/tree/main/packages/node/examples/next`}>The whole example</a></p>
      </section>

      <section aria-labelledby="express">
        <h2 id="express">A page with no framework</h2>
        <p>A feed is RSS, so a page can show one with nothing but what’s in the browser. In the example, this is a site that already existed, with its own API for notes, and Express serves the videos beside it.</p>
        <Frame src="/demo/express/index.html" title="The Express example's page, running" />
        <p className="quiet">Notes you add here stay in this page, as there’s no Express behind it.</p>
        <Source files={files('express', ['public/index.html', 'server.js'])} label="The example's files" />
        <p><a href={`${REPOSITORY}/tree/main/packages/node/examples/express`}>The whole example</a></p>
      </section>

      <section aria-labelledby="player">
        <h2 id="player">One video, with React</h2>
        <p>All it needs is the video’s link.</p>
        <PlayerDemo />
      </section>

      <section aria-labelledby="viewer">
        <h2 id="viewer">A feed to pick from, with React</h2>
        <p>It never plays anything itself, so you decide what picking a video does.</p>
        <ViewerDemo />
      </section>
    </main>
  );
}
