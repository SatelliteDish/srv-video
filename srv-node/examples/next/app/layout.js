import '@srv-video/react/styles.css';
import './site.css';

import Link from 'next/link';

import { FEED_URL } from '../lib/srv';

export const metadata = {
  title: { default: 'Slow Patterns', template: '%s · Slow Patterns' },
  description: 'Short, quiet films of simple rules making complicated pictures.',
  icons: { icon: 'data:,' },
};

// The address comes from settings that are only known once the site's running.
export const dynamic = 'force-dynamic';

export default function Layout({ children }) {
  return (
    <html lang="en">
      <body>
        <header className="bar">
          <Link href="/" className="name">Slow Patterns</Link>
          <nav><Link href="/videos">Videos</Link></nav>
        </header>
        <main>{children}</main>
        <footer>
          <p>No ads and no tracking: these videos are served from this site. Follow them in a srv app or any RSS reader:</p>
          <a href={FEED_URL}>{FEED_URL}</a>
        </footer>
      </body>
    </html>
  );
}
