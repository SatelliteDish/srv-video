import { Feed } from '../components/Feed.tsx';
import { highlight } from '../lib/markdown.ts';
import { NAMESPACE } from '../lib/site.ts';

const SMALLEST = `<rss version="2.0" xmlns:srv="${NAMESPACE}">
  <channel>
    <title>Cats</title>
    <link>https://videos.example</link>
    <description>Videos of my cats</description>
    <item>
      <title>First clip</title>
      <guid isPermaLink="false">first</guid>
      <srv:Meta>
        <srv:Title>First clip</srv:Title>
      </srv:Meta>
      <srv:sources>
        <srv:source url="https://videos.example/first.mp4" mime="video/mp4"/>
      </srv:sources>
    </item>
  </channel>
</rss>`;

export default function Home() {
  return (
    <main id="main" className="home">
      <section className="lead">
        <h1>An open format for video</h1>
        <p>
          srv does for video what RSS already does for podcasts. Creators publish from wherever they like, viewers follow them with whatever
          app they like, and no company sits in the middle.
        </p>
        <p>Anything that follows the format works with everything else that does, whatever it’s made with.</p>
      </section>

      <ul className="ways">
        <li><h2><a href="/docs">Watch and publish</a></h2><p>Apps for watching, and tools for running a host. The docs need no programming knowledge.</p></li>
        <li><h2><a href="/ns/1.0">Read the format</a></h2><p>Everything a host or client has to do, on one page. Only the first of its four layers is required.</p></li>
        <li><h2><a href="/examples">See examples</a></h2><p>Real sites showing srv videos, with their source beside them.</p></li>
      </ul>

      <section className="split">
        <div>
          <h2>This is a complete host</h2>
          <p>A feed is RSS, with a few elements that say where to play each video. One file like this and one video, on a web server, are enough to be followed from any srv app.</p>
          <p>Accounts, comments and managing a host from an app are layers on top. A host can have any of them, or none.</p>
          <p><a href="/ns/1.0#feeds-the-smallest-host">How it works</a></p>
        </div>
        <div className="prose" dangerouslySetInnerHTML={{ __html: highlight(SMALLEST, 'xml') }} />
      </section>

      <section>
        <h2>A feed, on any website</h2>
        <p>These videos are on a srv host of their own. This page only has the feed’s address.</p>
        <Feed />
      </section>
    </main>
  );
}
