import { findVideo } from '@srv-video/react/feed';
import { notFound } from 'next/navigation';

import { Watch } from '../../../components/Watch';
import { FEED_URL, getFeed } from '../../../lib/srv';

async function find(params) {
  const feed = await getFeed();
  const video = feed && findVideo(feed, decodeURIComponent((await params).id));
  return video ? { feed, video } : null;
}

/** What other sites show when someone shares this page. */
export async function generateMetadata({ params }) {
  const { meta } = (await find(params))?.video ?? {};
  if (!meta) return {};
  return {
    title: meta.title,
    description: meta.description,
    openGraph: { type: 'video.other', title: meta.title, description: meta.description ?? undefined, images: meta.thumbnail ? [meta.thumbnail] : [] },
  };
}

export default async function WatchPage({ params, searchParams }) {
  const found = await find(params);
  if (!found) notFound();
  const { feed, video } = found;
  return (
    <article className="watching">
      <Watch video={video} feedUrl={FEED_URL} access={feed.access} autoPlay={(await searchParams).play !== undefined} />
      {/* The player can show these itself, but here they're laid out to suit the site. */}
      <div className="about">
        <h1>{video.meta.title}</h1>
        {video.meta.description && <p className="prose">{video.meta.description}</p>}
        <dl>
          {video.published !== null && (
            <div>
              <dt>Published</dt>
              <dd>{new Date(video.published * 1000).toLocaleDateString('en-GB', { dateStyle: 'long', timeZone: 'UTC' })}</dd>
            </div>
          )}
          {video.meta.tags.length > 0 && (
            <div>
              <dt>About</dt>
              <dd>{video.meta.tags.join(', ')}</dd>
            </div>
          )}
        </dl>
      </div>
    </article>
  );
}
