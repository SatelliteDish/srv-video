// Feeds you follow. Local only: hosts aren't told.
import { create } from 'zustand';

import { db } from '../db';
import type { Feed } from '../protocol/feed';

export interface Follow { url: string; title: string; description: string; link: string; image: string | null }

const load = (): Follow[] =>
  db().getAllSync<Follow>('SELECT url, title, description, link, image FROM follows ORDER BY title COLLATE NOCASE');

interface FollowsState {
  follows: Follow[];
  load(): void;
  isFollowing(url: string): boolean;
  follow(url: string, feed: Feed): void;
  /** Follows feeds from another device, leaving alone any that are followed already. Returns how many are new. */
  add(follows: Follow[]): number;
  unfollow(url: string): void;
  /** Keeps a followed feed's details current whenever it loads. */
  refresh(url: string, feed: Feed): void;
}

const save = (url: string, feed: Feed) => db().runSync(
  `INSERT INTO follows (url, title, description, link, image) VALUES (?, ?, ?, ?, ?)
   ON CONFLICT (url) DO UPDATE SET title = excluded.title, description = excluded.description, link = excluded.link, image = excluded.image`,
  url, feed.title, feed.description, feed.link, feed.image,
);

export const useFollows = create<FollowsState>((set, get) => ({
  follows: [],
  load: () => set({ follows: load() }),
  isFollowing: (url) => get().follows.some((f) => f.url === url),
  follow(url, feed) { save(url, feed); set({ follows: load() }); },
  add(follows) {
    let added = 0;
    db().withTransactionSync(() => {
      for (const { url, title, description, link, image } of follows) {
        added += db().runSync('INSERT INTO follows (url, title, description, link, image) VALUES (?, ?, ?, ?, ?) ON CONFLICT (url) DO NOTHING', url, title, description, link, image).changes;
      }
    });
    set({ follows: load() });
    return added;
  },
  unfollow(url) { db().runSync('DELETE FROM follows WHERE url = ?', url); set({ follows: load() }); },
  refresh(url, feed) {
    const known = get().follows.find((f) => f.url === url);
    if (!known) return;
    if (known.title === feed.title && known.description === feed.description && known.link === feed.link && known.image === feed.image) return;
    save(url, feed);
    set({ follows: load() });
  },
}));
