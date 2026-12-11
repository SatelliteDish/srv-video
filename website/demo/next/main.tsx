// Runs the Next.js example's real pages in a browser. They're server components, which are only functions
// that can take a while to answer, so each is called and then what it gives is shown.
import '@srv-video/react/styles.css';
import 'example/app/site.css';

import Home from 'example/app/page.js';
import Layout from 'example/app/layout.js';
import Videos from 'example/app/videos/page.js';
import Watch from 'example/app/watch/[id]/page.js';
import { Component, use, useEffect, useState, Suspense, type ReactElement, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';

import { NotFound } from './navigation.tsx';
import { usePath } from './router.ts';

type Page = (props: object) => ReactElement | Promise<ReactElement>;

function open(path: string): Promise<ReactElement> {
  const url = new URL(path, 'https://example');
  const searchParams = Promise.resolve(Object.fromEntries(url.searchParams));
  const [, first = '', id] = url.pathname.split('/');
  const call = async (page: unknown, props: object = {}) => (page as Page)(props);
  if (first === '') return call(Home);
  if (first === 'videos') return call(Videos);
  if (first === 'watch' && id) return call(Watch, { params: Promise.resolve({ id }), searchParams });
  return Promise.reject(new NotFound('Not found'));
}

const Shown = ({ page }: { page: Promise<ReactElement> }) => use(page);

class Problems extends Component<{ children: ReactNode }, { problem: unknown }> {
  state = { problem: null as unknown };
  static getDerivedStateFromError = (problem: unknown) => ({ problem });
  render() {
    const { problem } = this.state;
    if (!problem) return this.props.children;
    return <p role="status">{problem instanceof NotFound ? "There's no page here." : "The videos couldn't be loaded."}</p>;
  }
}

function Site() {
  const path = usePath();
  const [page, setPage] = useState(() => ({ path, shown: open(path) }));
  if (page.path !== path) setPage({ path, shown: open(path) });
  useEffect(() => scrollTo(0, 0), [path]);
  // Nothing can go around the page, as the example's styles are about what's directly inside `main`.
  return <Problems key={path}><Suspense fallback={<p>Loading…</p>}><Shown page={page.shown} /></Suspense></Problems>;
}

// The components make links to a site with real pages. Each is changed as it's followed, rather than
// handled here, so that opening one in a new tab works too.
const follow = (e: MouseEvent) => {
  const link = (e.target as Element).closest('a');
  const href = link?.getAttribute('href');
  if (href?.startsWith('/')) link!.setAttribute('href', `#${href}`);
};
addEventListener('click', follow, { capture: true });
addEventListener('auxclick', follow, { capture: true });

// The example's layout is a whole document, and this already is one, so only what's in its body is used.
const layout = (Layout as unknown as (props: { children: ReactNode }) => ReactElement<{ children: ReactElement<{ children: ReactNode }> }>)({ children: <Site /> });
createRoot(document.getElementById('site')!).render(layout.props.children.props.children);
