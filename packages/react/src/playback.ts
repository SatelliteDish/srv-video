'use client';
// Getting a video into a <video>: choosing a source, changing quality, and what to try when one
// doesn't play.
import type Hls from 'hls.js';
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react';

import { useKeyed } from './hooks.js';
import { fetchResolutions } from './load.js';
import { HLS_MIME, type VideoSource } from './parse.js';
import { playlistUrl, qualities, type Quality } from './qualities.js';

/**
 * A host makes smaller sizes as they're watched. Starting one can take it up to 30 seconds when it's
 * busy, and then it asks to be tried again in 5.
 */
const HLS_CONFIG = {
  fragLoadPolicy: {
    default: {
      maxTimeToFirstByteMs: 45_000,
      maxLoadTimeMs: 120_000,
      timeoutRetry: { maxNumRetry: 2, retryDelayMs: 0, maxRetryDelayMs: 0 },
      errorRetry: { maxNumRetry: 6, retryDelayMs: 5_000, maxRetryDelayMs: 10_000 },
    },
  },
};

interface Choice {
  /** What someone picked, or null for the first that works. */
  picked: string | null;
  /** What to go back to if that fails. */
  previous: string | null;
  failed: readonly string[];
  /** Whether the last thing someone picked didn't work. */
  complained: boolean;
}

const START: Choice = { picked: null, previous: null, failed: [], complained: false };
const NO_SOURCES: [number, number][] | null = null;

export interface Playback {
  options: Quality[];
  current: Quality | null;
  pick: (url: string) => void;
  /** Nothing's left to try. */
  broken: boolean;
  /** The last change of quality didn't work, and what was playing carried on. */
  pickFailed: boolean;
}

export interface PlaybackOptions {
  /** Tells one video from another. Null plays nothing. */
  id: string | null;
  sources: VideoSource[];
  /** Whether to find out which sizes there are, even if the first works. */
  offerQualities: boolean;
  /** Read when a video starts loading: whether to play it without being asked. */
  shouldPlay: () => boolean;
}

export function usePlayback(element: RefObject<HTMLVideoElement | null>, { id, sources, offerQualities, shouldPlay }: PlaybackOptions): Playback {
  const key = id ?? '';
  const [choice, setChoice] = useKeyed<Choice>(key, START);
  // Null until it's known.
  const [sizes, setSizes] = useKeyed<[number, number][] | null>(key, NO_SOURCES);
  const playlist = id === null ? null : playlistUrl(sources);
  const wanted = playlist !== null && (offerQualities || choice.failed.length > 0);
  useEffect(() => {
    if (!wanted || playlist === null) return;
    let live = true;
    // Not being able to just means there's only the original.
    fetchResolutions(playlist).catch(() => []).then((found) => { if (live) setSizes(found); });
    return () => { live = false; };
  }, [wanted, playlist, setSizes]);

  // eslint-disable-next-line react-hooks/exhaustive-deps
  const options = useMemo(() => (id === null ? [] : qualities(sources, sizes ?? [])), [key, sizes]);
  const working = options.filter((o) => !choice.failed.includes(o.url));
  const current = working.find((o) => o.url === choice.picked) ?? working[0] ?? null;
  const broken = id !== null && current === null && !(wanted && sizes === null);

  /** Where to carry on from, after changing quality. */
  const resume = useRef<{ id: string; at: number; playing: boolean } | null>(null);
  const remember = useCallback(() => {
    const video = element.current;
    // A change that's still happening has its own place, which the element doesn't know about yet.
    if (video && (resume.current?.id !== key)) resume.current = { id: key, at: video.currentTime, playing: !video.paused && !video.ended };
  }, [element, key]);

  const fail = useCallback((url: string) => {
    remember();
    setChoice((old) => ({
      picked: old.previous,
      previous: null,
      failed: old.failed.includes(url) ? old.failed : [...old.failed, url],
      complained: old.picked === url && old.previous !== null,
    }));
  }, [remember, setChoice]);

  const currentUrl = current?.url ?? null;
  const pick = useCallback((url: string) => {
    if (url === currentUrl) return;
    remember();
    // Picking something again is worth another try.
    setChoice((old) => ({ picked: url, previous: currentUrl, failed: old.failed.filter((f) => f !== url), complained: false }));
  }, [currentUrl, remember, setChoice]);

  const play = useRef(shouldPlay);
  play.current = shouldPlay;
  const [, setLoaded] = useState<string | null>(null);
  const isHls = current?.hls ?? false;
  useEffect(() => {
    const video = element.current;
    if (!video || currentUrl === null) return;
    let live = true;
    let hls: Hls | null = null;
    const place = resume.current?.id === key ? resume.current : null;
    const playing = place ? place.playing : play.current();
    // Browsers can refuse to play with sound before someone's used the page. Then it waits for them.
    const start = () => { if (playing) video.play().catch(() => undefined); };

    const onMetadata = () => {
      if (place) video.currentTime = place.at;
      resume.current = null;
      if (isHls) start();
      setLoaded(currentUrl);
    };
    const onError = () => { if (live && !hls) fail(currentUrl); };
    video.addEventListener('loadedmetadata', onMetadata, { once: true });
    video.addEventListener('error', onError);

    const direct = () => {
      video.src = currentUrl;
      start();
    };
    if (!isHls) direct();
    else {
      // Only fetched if it's needed, as it's bigger than everything else here put together.
      import('hls.js').then(
        ({ default: HlsPlayer }) => {
          if (!live) return;
          if (!HlsPlayer.isSupported()) {
            if (video.canPlayType(HLS_MIME)) direct();
            else fail(currentUrl);
            return;
          }
          hls = new HlsPlayer(HLS_CONFIG);
          let recovered = false;
          hls.on(HlsPlayer.Events.ERROR, (_event, data) => {
            if (!data.fatal || !live) return;
            if (data.type === HlsPlayer.ErrorTypes.MEDIA_ERROR && !recovered) {
              recovered = true;
              hls?.recoverMediaError();
            } else fail(currentUrl);
          });
          hls.loadSource(currentUrl);
          hls.attachMedia(video);
        },
        () => { if (live) fail(currentUrl); },
      );
    }
    return () => {
      live = false;
      video.removeEventListener('loadedmetadata', onMetadata);
      video.removeEventListener('error', onError);
      hls?.destroy();
      // Stops it downloading, as otherwise the browser carries on.
      video.removeAttribute('src');
      video.load();
    };
  }, [element, key, currentUrl, isHls, fail]);

  return { options, current, pick, broken, pickFailed: choice.complained };
}
