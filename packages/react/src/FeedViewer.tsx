'use client';
import { useState, type MouseEvent, type ReactNode } from 'react';

import { feedStatus, useFeed } from './hooks.js';
import { isLocked, type Feed, type Video } from './parse.js';
import { classes, statusText, withLabels, type Customization } from './parts.js';
import type { SelectedVideo } from './recommend.js';
import { absoluteUrl, webUrl } from './url.js';

export type FeedViewerPart =
  | 'header' | 'headerImage' | 'headerTitle' | 'headerDescription'
  | 'grid' | 'item' | 'card' | 'thumbnail' | 'title' | 'description' | 'badge'
  | 'more' | 'status';

export interface FeedViewerProps extends Customization<FeedViewerPart> {
  /** The feed's address. One on this site can start with `/`. */
  url: string;
  /**
   * The same feed, if a server already loaded it, to show straight away. Give it the whole feed, as
   * everything else on the page that uses this feed shares it. To show less, use `filter`.
   */
  initialFeed?: Feed;
  /** Called with the video someone picks. It has everything `VideoPlayer` needs. */
  onSelect?: (selected: SelectedVideo) => void;
  /** The `guid` of the video to mark as the current one. */
  selectedId?: string | null;
  /**
   * Makes each card a link, such as to a page of its own. With `onSelect` too, an ordinary click
   * calls that instead, and the link is for opening in a new tab.
   */
  hrefFor?: (video: Video) => string;
  /** Which videos to show, if not all of them. `index` counts from the newest, which is 0. */
  filter?: (video: Video, index: number) => boolean;
  /** How many to show at first, and how many more each time. */
  pageSize?: number;
  /** The feed's picture and title. */
  showHeader?: boolean;
  /** Descriptions, of each video and, with `showHeader`, of the feed. */
  showDescriptions?: boolean;
  /** Replaces what's inside a card. The card still handles being picked. */
  renderCard?: (video: Video, state: { selected: boolean; locked: boolean }) => ReactNode;
}

/** Whether a click should do what the browser does with it, such as opening a new tab. */
const isForBrowser = (e: MouseEvent): boolean => e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey;

/** A feed's videos, to pick from. It doesn't play them: that's up to `onSelect` or `hrefFor`. */
export function FeedViewer({
  url, initialFeed, onSelect, selectedId = null, hrefFor, filter, pageSize = 12, showHeader = false, showDescriptions = false, renderCard,
  className, style, classNames = {}, labels: givenLabels, renderStatus,
}: FeedViewerProps) {
  const state = useFeed(url, initialFeed);
  const [pages, setPages] = useState(1);
  const labels = withLabels(givenLabels);
  const { feed } = state;
  const videos = (filter ? feed?.videos.filter((video, i) => filter(video, i)) : feed?.videos) ?? [];
  const status = feedStatus(state) ?? (videos.length ? null : 'empty');

  const card = (video: Video, access: Feed['access']) => {
    const selected = selectedId !== null && video.guid === selectedId;
    const locked = isLocked(access, video);
    const thumbnail = webUrl(video.meta.thumbnail);
    const inside = renderCard ? renderCard(video, { selected, locked }) : (
      <>
        <span className={classes('srv-thumbnail', classNames.thumbnail)}>
          {thumbnail && <img src={thumbnail} alt="" loading="lazy" decoding="async" />}
          {locked && <span className={classes('srv-badge', classNames.badge)}>{labels.locked}</span>}
        </span>
        <span className={classes('srv-card-title', classNames.title)}>{video.meta.title}</span>
        {showDescriptions && video.meta.description && (
          <span className={classes('srv-card-description', classNames.description)}>{video.meta.description}</span>
        )}
      </>
    );
    const props = { className: classes('srv-card', classNames.card), 'aria-current': selected || undefined, 'data-selected': selected || undefined, 'data-locked': locked || undefined };
    const select = onSelect && (() => onSelect({ video, feedUrl: absoluteUrl(url), access }));
    if (hrefFor) {
      return (
        <a {...props} href={hrefFor(video)} onClick={select && ((e) => { if (!isForBrowser(e)) { e.preventDefault(); select(); } })}>{inside}</a>
      );
    }
    return select ? <button {...props} type="button" onClick={select}>{inside}</button> : <div {...props}>{inside}</div>;
  };

  const shown = videos.slice(0, pages * pageSize);
  const image = webUrl(feed?.image);
  return (
    <section className={classes('srv-feed', className)} style={style} aria-busy={status === 'loading' || undefined}>
      {showHeader && feed && (
        <header className={classes('srv-feed-header', classNames.header)}>
          {image && <img className={classes('srv-feed-image', classNames.headerImage)} src={image} alt="" />}
          <h2 className={classes('srv-feed-title', classNames.headerTitle)}>{feed.title}</h2>
          {showDescriptions && feed.description && <p className={classes('srv-feed-description', classNames.headerDescription)}>{feed.description}</p>}
        </header>
      )}
      {status && (renderStatus ? renderStatus(status) : <p className={classes('srv-status', classNames.status)} role="status">{statusText(status, labels)}</p>)}
      {feed && shown.length > 0 && (
        <ul className={classes('srv-grid', classNames.grid)}>
          {shown.map((video, i) => <li key={video.guid ?? i} className={classes('srv-grid-item', classNames.item)}>{card(video, feed.access)}</li>)}
        </ul>
      )}
      {shown.length < videos.length && (
        <button type="button" className={classes('srv-button', 'srv-more', classNames.more)} onClick={() => setPages((n) => n + 1)}>{labels.showMore}</button>
      )}
    </section>
  );
}
