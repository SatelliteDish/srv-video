'use client';
import { useCallback, useEffect, useMemo, useState } from 'react';

import { forgetFeed, LoadError, loadFeed, shareFeed } from './load.js';
import type { Feed } from './parse.js';
import type { Status } from './parts.js';
import { findCandidates, newest, type RecommendationAlgorithm, type SelectedVideo, type Suggestion } from './recommend.js';
import { absoluteUrl } from './url.js';

/**
 * State belonging to one thing, such as a video. When `key` changes it's `initial` again straight
 * away, rather than after showing the last one's for a moment.
 */
export function useKeyed<T>(key: string, initial: T): [T, (value: T | ((old: T) => T)) => void] {
  const [state, setState] = useState({ key, value: initial });
  const set = useCallback(
    (value: T | ((old: T) => T)) =>
      setState((old) => {
        const was = old.key === key ? old.value : initial;
        return { key, value: typeof value === 'function' ? (value as (old: T) => T)(was) : value };
      }),
    // `initial` is only ever a constant.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [key],
  );
  return [state.key === key ? state.value : initial, set];
}

export interface FeedState {
  /** `ready` once there's a feed, even if it has no videos in it. */
  status: 'loading' | 'ready' | 'members-only' | 'not-found' | 'error';
  feed: Feed | null;
  error: LoadError | null;
  /** Loads it again. */
  reload: () => void;
}

type Loaded = Omit<FeedState, 'reload'>;

const LOADING: Loaded = { status: 'loading', feed: null, error: null };

/** A feed. Everything on a page that uses the same one shares a copy. Null loads nothing. */
export function useFeed(url: string | null, initialFeed?: Feed | null): FeedState {
  const [state, setState] = useKeyed<Loaded>(url ?? '', LOADING);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (url === null) return;
    const full = absoluteUrl(url);
    if (initialFeed && attempt === 0) {
      shareFeed(full, Promise.resolve(initialFeed));
      return;
    }
    let live = true;
    loadFeed(full).then(
      (feed) => { if (live) setState({ status: 'ready', feed, error: null }); },
      (e: unknown) => {
        const error = e instanceof LoadError ? e : new LoadError('error', String(e));
        if (live) setState({ status: error.problem, feed: null, error });
      },
    );
    return () => { live = false; };
  }, [url, initialFeed, attempt, setState]);
  const reload = useCallback(() => {
    if (url !== null) forgetFeed(absoluteUrl(url));
    setAttempt((n) => n + 1);
  }, [url]);
  return useMemo(() => {
    const shown: Loaded = state.status === 'loading' && initialFeed ? { status: 'ready', feed: initialFeed, error: null } : state;
    return { ...shown, reload };
  }, [state, initialFeed, reload]);
}

/** The message for a feed, or null once there's something in it to show. */
export const feedStatus = ({ status, feed }: FeedState): Status | null => (status !== 'ready' ? status : feed?.videos.length ? null : 'empty');

export interface SuggestionOptions {
  /** Links to more videos, or to whole feeds, to suggest along with the current video's own feed. */
  suggested?: readonly string[];
  /** How to order them. Define it outside your component, or it runs again on every render. */
  recommendationAlgorithm?: RecommendationAlgorithm;
  maxSuggestions?: number;
}

const NONE: readonly string[] = [];
const NOTHING: Suggestion[] = [];

/** What to watch after `current`. Null loads nothing, such as until it's needed. */
export function useSuggestions(
  current: SelectedVideo | null,
  { suggested = NONE, recommendationAlgorithm = newest, maxSuggestions = 6 }: SuggestionOptions = {},
): Suggestion[] {
  const feedUrl = current && absoluteUrl(current.feedUrl);
  // By what's in it, as it's often written where it's used, and so is new every time.
  const asked = suggested.map(absoluteUrl).join('\n');
  const key = current ? `${feedUrl}#${current.video.guid}\n${asked}` : '';
  const [candidates, setCandidates] = useKeyed<Suggestion[]>(key, NOTHING);
  useEffect(() => {
    if (!current || !feedUrl) return;
    let live = true;
    void findCandidates({ ...current, feedUrl }, asked === '' ? [] : asked.split('\n'), loadFeed).then((found) => { if (live) setCandidates(found); });
    return () => { live = false; };
    // `key` covers which video it is.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, setCandidates]);
  return useMemo(
    () => (current && candidates.length ? recommendationAlgorithm(current, [...candidates]).slice(0, maxSuggestions) : NOTHING),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [key, candidates, recommendationAlgorithm, maxSuggestions],
  );
}
