// Paging through recommendations for a screen. A new seed each time means a new shuffle.
import { useCallback, useEffect, useRef, useState } from 'react';

import { feedProvider } from './feeds';
import { Recommender, type Recommendation } from './recommend';

export function useRecommendations(make: ((seed: number, followed: string[]) => Recommender) | null, followed: string[], key: string) {
  const [items, setItems] = useState<Recommendation[]>([]);
  const [loading, setLoading] = useState(false);
  const [done, setDone] = useState(false);
  const recommender = useRef<Recommender | null>(null);
  const generation = useRef(0);

  const nextPage = useCallback(async () => {
    const r = recommender.current;
    if (!r) return;
    const mine = generation.current;
    setLoading(true);
    const page = await r.nextPage().catch(() => [] as Recommendation[]);
    if (mine !== generation.current) return;
    setItems((old) => [...old, ...page]);
    setDone(r.isDone() || page.length === 0);
    setLoading(false);
    void r.preload().catch(() => undefined);
  }, []);

  const restart = useCallback(() => {
    generation.current++;
    setItems([]);
    setDone(false);
    recommender.current = make ? make(Math.floor(Math.random() * 2 ** 32), followed) : null;
    if (recommender.current) void nextPage(); else setLoading(false);
    // `key` is what `make` depends on, as callers pass a new function each render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  // Starts paging, and starts over when what it depends on changes.
  useEffect(() => { restart(); }, [restart]); // eslint-disable-line react-hooks/set-state-in-effect

  return { items, loading, done, nextPage, restart };
}

export { feedProvider };
