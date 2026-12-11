'use client';
import { useEffect, useRef, useState, type ReactNode } from 'react';

import { useFeed, useKeyed, useSuggestions, type SuggestionOptions } from './hooks.js';
import { countView, fetchLikes, fetchViews } from './load.js';
import { findVideo, isLocked, videoLink, type Access, type Video } from './parse.js';
import { classes, statusText, withLabels, type Customization, type Labels, type Status } from './parts.js';
import { usePlayback } from './playback.js';
import { downloadUrl } from './qualities.js';
import type { SelectedVideo, Suggestion } from './recommend.js';
import { absoluteUrl, parseVideoRef, webUrl } from './url.js';

export type VideoPlayerPart =
  | 'frame' | 'video' | 'title' | 'description' | 'status' | 'notice'
  | 'controls' | 'counts' | 'quality' | 'download' | 'copyLink'
  | 'endScreen' | 'replay' | 'suggestions' | 'suggestion' | 'countdown';

/** Which video: a link to it, or one picked from a `FeedViewer`. */
export type VideoPlayerSource =
  | { /** Such as `https://videos.example/feeds/cats.xml#a1B2c3`. */ src: string; video?: undefined; feedUrl?: undefined; access?: undefined }
  | { src?: undefined; video: Video; /** The feed it's in. */ feedUrl: string; /** Who can watch it. */ access?: Access };

export type VideoPlayerProps = VideoPlayerSource & SuggestionOptions & Customization<VideoPlayerPart> & {
  /** A button that saves the original video. */
  allowDownload?: boolean;
  /** Views and likes. */
  showCounts?: boolean;
  /** A menu of sizes, when there's more than one. */
  showQuality?: boolean;
  /** A button that copies the video's link, for opening in a srv app. */
  showCopyLink?: boolean;
  showTitle?: boolean;
  showDescription?: boolean;
  /** What to watch next, over the picture once it ends. */
  showSuggestions?: boolean;
  /** Plays the first suggestion by itself, a few seconds after the video ends. */
  autoPlayNext?: boolean;
  /**
   * Called with a suggestion that's picked, or that's next. Without this, the player changes to it
   * by itself.
   */
  onSelect?: (selected: SelectedVideo) => void;
  /** Replaces how each suggestion looks. It still handles being picked. */
  renderSuggestion?: (suggestion: Suggestion) => ReactNode;
  /** Plays this video without being asked to. Browsers often only allow that with `muted`. */
  autoPlay?: boolean;
  muted?: boolean;
  onPlay?: () => void;
  onEnded?: () => void;
  onError?: () => void;
};

const NEXT_SECONDS = 5;
const COPIED_MS = 2_000;

/** Finds what to play, from whichever way it was given. */
function useSelected({ src, video, feedUrl, access = 'public' }: VideoPlayerSource): { selected: SelectedVideo | null; status: Status | null } {
  const link = src === undefined ? null : absoluteUrl(src);
  // Before the page is running, a link on the same site can't be read yet.
  const ref = link === null ? null : parseVideoRef(link);
  const state = useFeed(ref?.feedUrl ?? null);
  if (video) return { selected: { video, feedUrl: absoluteUrl(feedUrl), access }, status: null };
  if (!ref) return { selected: null, status: src?.startsWith('/') ? 'loading' : 'error' };
  if (state.status !== 'ready' || !state.feed) return { selected: null, status: state.status === 'ready' ? 'error' : state.status };
  const found = findVideo(state.feed, ref.guid);
  return found ? { selected: { video: found, feedUrl: ref.feedUrl, access: state.feed.access }, status: null } : { selected: null, status: 'not-found' };
}

const identify = ({ feedUrl, video }: SelectedVideo): string => `${feedUrl}#${video.guid ?? video.sources[0]?.url ?? ''}`;

/** A video, with what's needed to watch it. Everything around the picture can be turned off. */
export function VideoPlayer(props: VideoPlayerProps) {
  const {
    allowDownload = false, showCounts = true, showQuality = true, showCopyLink = true, showTitle = false, showDescription = false,
    showSuggestions = true, autoPlayNext = false, suggested, recommendationAlgorithm, maxSuggestions, onSelect, renderSuggestion,
    autoPlay = false, muted = false, onPlay, onEnded, onError, className, style, classNames = {}, renderStatus,
  } = props;
  const labels = withLabels(props.labels);

  const asked = useSelected(props);
  // What the player changed to by itself, until it's asked for something else.
  const askedFor = props.src ?? identify({ video: props.video, feedUrl: props.feedUrl, access: 'public' });
  const [moved, setMoved] = useKeyed<SelectedVideo | null>(askedFor, null);
  const selected = moved ?? asked.selected;
  const id = selected && identify(selected);
  const locked = selected !== null && isLocked(selected.access, selected.video);

  const element = useRef<HTMLVideoElement>(null);
  // Whether the next video is a continuation of this one, and so should play without being asked.
  const carryOn = useRef(false);
  const playable = locked ? null : id;
  const playback = usePlayback(element, {
    id: playable,
    sources: selected?.video.sources ?? [],
    offerQualities: showQuality,
    shouldPlay: () => carryOn.current || autoPlay,
  });
  const [started, setStarted] = useKeyed(id ?? '', false);
  const [ended, setEnded] = useKeyed(id ?? '', false);
  const status: Status | null = selected ? (locked ? 'members-only' : playback.broken ? 'error' : null) : asked.status;

  const counts = useCounts(showCounts && playable !== null ? selected!.video : null, id ?? '');
  const suggestions = useSuggestions(started && (showSuggestions || autoPlayNext) ? selected : null, { suggested, recommendationAlgorithm, maxSuggestions });

  useEffect(() => { if (playable !== null) carryOn.current = false; }, [playable]);
  const broken = useRef(onError);
  broken.current = onError;
  useEffect(() => { if (playback.broken) broken.current?.(); }, [playback.broken]);

  const choose = ({ video, feedUrl, access }: Suggestion) => {
    const next = { video, feedUrl, access };
    carryOn.current = true;
    if (onSelect) onSelect(next);
    else setMoved(next);
  };
  const replay = () => { void element.current?.play().catch(() => undefined); };

  const viewed = useRef<string | null>(null);
  const onPlaying = () => {
    setStarted(true);
    const viewsUrl = webUrl(selected?.video.viewsUrl);
    // Once for each time a video is opened, however often it's paused or played again.
    if (id === null || viewed.current === id) return;
    viewed.current = id;
    if (viewsUrl) countView(viewsUrl).then(counts.setViews, () => undefined);
  };

  const meta = selected?.video.meta;
  const [width, height] = selected?.video.sources[0]?.dimensions ?? [16, 9];
  return (
    <div className={classes('srv-player', className)} style={style}>
      <div className={classes('srv-frame', classNames.frame)} style={{ aspectRatio: width && height ? `${width} / ${height}` : '16 / 9' }}>
        <video
          ref={element}
          className={classes('srv-video', classNames.video)}
          hidden={status !== null}
          controls
          // The button is the one way to download, so that turning it off does.
          controlsList="nodownload"
          playsInline
          preload="metadata"
          muted={muted}
          poster={webUrl(meta?.thumbnail)}
          aria-label={meta?.title}
          onPlay={() => { setEnded(false); onPlay?.(); }}
          onPlaying={onPlaying}
          onSeeking={() => { if (!element.current?.ended) setEnded(false); }}
          onEnded={() => { setEnded(true); onEnded?.(); }}
        />
        {status && (renderStatus ? renderStatus(status) : <p className={classes('srv-status', classNames.status)} role="status">{statusText(status, labels)}</p>)}
        {ended && !status && suggestions.length > 0 && (
          <EndScreen
            key={id}
            suggestions={suggestions}
            showSuggestions={showSuggestions}
            autoPlayNext={autoPlayNext}
            choose={choose}
            replay={replay}
            labels={labels}
            classNames={classNames}
            renderSuggestion={renderSuggestion}
          />
        )}
      </div>
      {showTitle && meta && <h2 className={classes('srv-title', classNames.title)}>{meta.title}</h2>}
      {selected && (
        <Controls
          key={`controls ${id}`}
          selected={selected}
          playback={playback}
          counts={counts}
          show={{ quality: showQuality && !status, download: allowDownload && !status, copyLink: showCopyLink }}
          labels={labels}
          classNames={classNames}
        />
      )}
      {showDescription && meta?.description && <p className={classes('srv-description', classNames.description)}>{meta.description}</p>}
    </div>
  );
}

interface Counts {
  views: number | null;
  likes: number | null;
  setViews: (views: number | null) => void;
}

/** A video's views and likes, or nulls if they aren't wanted or can't be had. */
function useCounts(video: Video | null, id: string): Counts {
  const [views, setViews] = useKeyed<number | null>(id, null);
  const [likes, setLikes] = useKeyed<number | null>(id, null);
  const viewsUrl = webUrl(video?.viewsUrl);
  const ratingUrl = webUrl(video?.ratingUrl);
  useEffect(() => {
    let live = true;
    // Watching can be counted before this is answered, and that count is the newer one.
    if (viewsUrl) fetchViews(viewsUrl).then((n) => { if (live) setViews((old) => (old === null || (n ?? 0) > old ? n : old)); }, () => undefined);
    if (ratingUrl) fetchLikes(ratingUrl).then((n) => { if (live) setLikes(n); }, () => undefined);
    return () => { live = false; };
  }, [viewsUrl, ratingUrl, setViews, setLikes]);
  return { views: video && views, likes: video && likes, setViews };
}

interface ControlsProps {
  selected: SelectedVideo;
  playback: ReturnType<typeof usePlayback>;
  counts: Counts;
  show: { quality: boolean; download: boolean; copyLink: boolean };
  labels: Labels;
  classNames: Partial<Record<VideoPlayerPart, string>>;
}

function Controls({ selected, playback, counts, show, labels, classNames }: ControlsProps) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), COPIED_MS);
    return () => clearTimeout(timer);
  }, [copied]);

  const link = show.copyLink ? videoLink(selected.feedUrl, selected.video) : null;
  const download = show.download ? downloadUrl(selected.video.sources) : null;
  const { options, current, pick, pickFailed } = playback;
  const pickable = show.quality && options.length > 1 && current;
  const numbers = [counts.views !== null && labels.views(counts.views), counts.likes !== null && labels.likes(counts.likes)].filter(Boolean);
  if (!link && !download && !pickable && numbers.length === 0) return null;

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(link!);
      setCopied(true);
    } catch {
      // Pages without HTTPS can't use the clipboard, so let it be copied by hand.
      window.prompt(labels.copyLink, link!);
    }
  };
  return (
    <div className={classes('srv-controls', classNames.controls)}>
      {numbers.length > 0 && <span className={classes('srv-counts', classNames.counts)}>{numbers.join(' · ')}</span>}
      {pickFailed && <span className={classes('srv-notice', classNames.notice)} role="status">{labels.qualityFailed}</span>}
      {pickable && (
        <select className={classes('srv-button', 'srv-quality', classNames.quality)} aria-label={labels.quality} value={current.url} onChange={(e) => pick(e.target.value)}>
          {options.map((o) => <option key={o.url} value={o.url}>{labels.qualityOption(o.size, o.original)}</option>)}
        </select>
      )}
      {download && (
        // In a new tab for hosts that don't know how to send a download, and play it instead.
        <a className={classes('srv-button', 'srv-download', classNames.download)} href={download} download target="_blank" rel="noopener noreferrer">{labels.download}</a>
      )}
      {link && (
        <button type="button" className={classes('srv-button', 'srv-copy-link', classNames.copyLink)} onClick={() => void copy()}>
          <span aria-live="polite">{copied ? labels.copied : labels.copyLink}</span>
        </button>
      )}
    </div>
  );
}

interface EndScreenProps {
  suggestions: Suggestion[];
  showSuggestions: boolean;
  autoPlayNext: boolean;
  choose: (suggestion: Suggestion) => void;
  replay: () => void;
  labels: Labels;
  classNames: Partial<Record<VideoPlayerPart, string>>;
  renderSuggestion?: (suggestion: Suggestion) => ReactNode;
}

/** Only there once a video has ended, so being there at all is what starts the countdown. */
function EndScreen({ suggestions, showSuggestions, autoPlayNext, choose, replay, labels, classNames, renderSuggestion }: EndScreenProps) {
  const [seconds, setSeconds] = useState<number | null>(autoPlayNext ? NEXT_SECONDS : null);
  const next = suggestions[0];
  const latest = useRef({ choose, next });
  latest.current = { choose, next };
  useEffect(() => {
    if (seconds === null) return;
    const timer = setTimeout(() => {
      if (seconds > 1) setSeconds(seconds - 1);
      else {
        setSeconds(null);
        if (latest.current.next) latest.current.choose(latest.current.next);
      }
    }, 1000);
    return () => clearTimeout(timer);
  }, [seconds]);

  if (!showSuggestions && seconds === null) return null;
  return (
    <div className={classes('srv-end-screen', classNames.endScreen)}>
      <div className="srv-end-actions">
        <button type="button" className={classes('srv-button', 'srv-replay', classNames.replay)} onClick={replay}>{labels.replay}</button>
        {seconds !== null && next && (
          <div className={classes('srv-countdown', classNames.countdown)}>
            <span>{labels.playingNext(next.video.meta.title, seconds)}</span>
            <button type="button" className="srv-button" onClick={() => setSeconds(null)}>{labels.cancel}</button>
          </div>
        )}
      </div>
      {showSuggestions && (
        <ul className={classes('srv-suggestions', classNames.suggestions)} aria-label={labels.suggestions}>
          {suggestions.map((suggestion) => {
            const { meta } = suggestion.video;
            const thumbnail = webUrl(meta.thumbnail);
            return (
              <li key={identify(suggestion)}>
                <button type="button" className={classes('srv-suggestion', classNames.suggestion)} onClick={() => choose(suggestion)}>
                  {renderSuggestion ? renderSuggestion(suggestion) : (
                    <>
                      <span className="srv-thumbnail">{thumbnail && <img src={thumbnail} alt="" decoding="async" />}</span>
                      <span className="srv-card-title">{meta.title}</span>
                    </>
                  )}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
