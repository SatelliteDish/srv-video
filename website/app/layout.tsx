import '@srv-video/react/styles.css';
import './site.css';

import type { Metadata, Viewport } from 'next';
import type { ReactNode } from 'react';

import { NavLink } from '../components/NavLink.tsx';
import { REPOSITORY, SITE } from '../lib/site.ts';

export const metadata: Metadata = {
  metadataBase: new URL(SITE),
  title: { default: 'srv: an open format for video', template: '%s · srv' },
  description: 'An open format for publishing video and following the people who make it.',
  icons: { icon: '/icon.svg' },
};

export const viewport: Viewport = { colorScheme: 'light dark' };

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <html lang="en">
      <body>
        <a className="skip" href="#main">Skip to the page</a>
        <header className="bar">
          <a href="/" className="name">srv</a>
          <nav aria-label="Site">
            <NavLink href="/docs">Docs</NavLink>
            <NavLink href="/ns/1.0">Format</NavLink>
            <NavLink href="/examples">Examples</NavLink>
            <a href={REPOSITORY}>GitHub</a>
          </nav>
        </header>
        {children}
        <footer className="foot">
          <p>srv is free and open source, under the <a href={`${REPOSITORY}/blob/main/LICENSE`}>MIT License</a>. This site has no ads or tracking.</p>
          <p><a href="/transfer">Transfer server</a></p>
        </footer>
      </body>
    </html>
  );
}
