import { NothingYet } from '../../components/NothingYet';
import { Browse } from '../../components/Browse';
import { FEED_URL, getFeed } from '../../lib/srv';

export const metadata = { title: 'Videos' };

export default async function Videos() {
  const feed = await getFeed();
  if (!feed?.videos.length) return <NothingYet />;
  return (
    <>
      <h1>Videos</h1>
      <Browse url={FEED_URL} feed={feed} />
    </>
  );
}
