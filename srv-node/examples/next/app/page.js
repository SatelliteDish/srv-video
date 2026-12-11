import Link from 'next/link';

import { NothingYet } from '../components/NothingYet';
import { Recent } from '../components/Recent';
import { Rule30 } from '../components/Rule30';
import { FEED_URL, getFeed } from '../lib/srv';

export default async function Home() {
  const feed = await getFeed();
  if (!feed?.videos.length) return <NothingYet />;
  const [latest] = feed.videos;
  return (
    <>
      <section className="masthead">
        <Rule30 />
        <h1>{feed.title}</h1>
        <p>{feed.description}</p>
      </section>
      <section className="latest">
        <Link href={`/watch/${latest.guid}`} className="still" tabIndex={-1} aria-hidden="true">
          {latest.meta.thumbnail && <img src={latest.meta.thumbnail} alt="" />}
        </Link>
        <div>
          <p className="label">Newest</p>
          <h2><Link href={`/watch/${latest.guid}`}>{latest.meta.title}</Link></h2>
          <p className="prose">{latest.meta.description}</p>
          <Link href={`/watch/${latest.guid}`} className="watch">Watch</Link>
        </div>
      </section>
      <section>
        <h2>Before that</h2>
        <Recent url={FEED_URL} feed={feed} />
        <p><Link href="/videos">All {feed.videos.length} videos</Link></p>
      </section>
    </>
  );
}
