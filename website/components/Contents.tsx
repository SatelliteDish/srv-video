'use client';
import { useEffect, useState } from 'react';

export interface Entry { id: string; title: string; inside?: Entry[] }

/** What's on a page, marking the part being read. It's only links, so it works without JavaScript. */
export function Contents({ entries, label = 'On this page' }: { entries: Entry[]; label?: string }) {
  const [current, setCurrent] = useState<string | null>(null);

  useEffect(() => {
    const ids = entries.flatMap((entry) => [entry.id, ...(entry.inside ?? []).map(({ id }) => id)]);
    const headings = ids.flatMap((id) => document.getElementById(id) ?? []);
    let waiting = 0;
    const update = () => {
      waiting = 0;
      // The last one that's reached the top, or the last of all at the end of the page.
      const atEnd = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
      const reached = headings.filter((heading) => heading.getBoundingClientRect().top < 120);
      setCurrent((atEnd ? headings.at(-1) : reached.at(-1))?.id ?? null);
    };
    const onScroll = () => { waiting ||= requestAnimationFrame(update); };
    update();
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => { window.removeEventListener('scroll', onScroll); cancelAnimationFrame(waiting); };
  }, [entries]);

  const link = ({ id, title }: Entry) => <a href={`#${id}`} aria-current={current === id ? 'location' : undefined}>{title}</a>;
  return (
    <nav className="contents" aria-label={label}>
      <p className="label">{label}</p>
      <ul>
        {entries.map((entry) => (
          <li key={entry.id}>
            {link(entry)}
            {/* Only the part being read is open, as the format has far too many to show at once. */}
            {entry.inside && entry.inside.length > 0 && (current === entry.id || entry.inside.some(({ id }) => id === current)) && (
              <ul>{entry.inside.map((inner) => <li key={inner.id}>{link(inner)}</li>)}</ul>
            )}
          </li>
        ))}
      </ul>
    </nav>
  );
}
