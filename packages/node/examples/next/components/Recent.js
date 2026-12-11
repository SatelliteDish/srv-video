'use client';
import { FeedViewer } from '@srv-video/react';

/** The few videos before the newest, that each link to their own page. */
export function Recent({ url, feed }) {
  return <FeedViewer url={url} initialFeed={feed} filter={(_video, i) => i >= 1 && i <= 4} hrefFor={(video) => `/watch/${encodeURIComponent(video.guid)}`} />;
}
