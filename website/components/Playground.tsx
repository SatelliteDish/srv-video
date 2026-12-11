'use client';
import { FeedViewer, VideoPlayer, useFeed, type Feed } from '@srv-video/react';
import { useState, type ReactNode } from 'react';

import { useExampleFeed } from './settings.ts';

interface Option { prop: string; label: string; on: boolean }

const PLAYER: Option[] = [
  { prop: 'showTitle', label: 'Title', on: true },
  { prop: 'showDescription', label: 'Description', on: false },
  { prop: 'allowDownload', label: 'Download button', on: false },
  { prop: 'autoPlayNext', label: 'Play the next one', on: false },
];
const VIEWER: Option[] = [
  { prop: 'showHeader', label: 'Title', on: false },
  { prop: 'showDescriptions', label: 'Descriptions', on: false },
];

function useOptions(options: Option[]) {
  const [on, setOn] = useState(() => Object.fromEntries(options.map(({ prop, on: start }) => [prop, start])));
  const controls = (
    <fieldset className="options">
      <legend>Options</legend>
      {options.map(({ prop, label }) => (
        <label key={prop}><input type="checkbox" checked={on[prop]} onChange={(e) => setOn({ ...on, [prop]: e.target.checked })} />{label}</label>
      ))}
    </fieldset>
  );
  return { on, controls, props: options.filter(({ prop }) => on[prop]).map(({ prop }) => `\n  ${prop}`).join('') };
}

const Shown = ({ controls, code, children }: { controls: ReactNode; code: string; children: ReactNode }) => (
  <div className="shown">
    <div className="result">{children}</div>
    <div className="source">
      {controls}
      {/* Says what's shown now, so it can't be coloured ahead of time like the rest of the site's code. */}
      <pre tabIndex={0}><code>{code}</code></pre>
    </div>
  </div>
);

/** `VideoPlayer` with some of its options, and what to write for what's shown. */
export function PlayerDemo() {
  const url = useExampleFeed();
  return url ? <Player url={url} /> : <p className="quiet">Loading…</p>;
}

function Player({ url }: { url: string }) {
  const { feed } = useFeed(url);
  const { on, controls, props } = useOptions(PLAYER);
  const link = feed?.videos[0]?.guid ? `${url}#${feed.videos[0].guid}` : null;
  return (
    <Shown controls={controls} code={`<VideoPlayer\n  src="${link ?? `${url}#…`}"${props}\n/>`}>
      {link ? <VideoPlayer src={link} {...on} /> : <Missing url={url} />}
    </Shown>
  );
}

/** `FeedViewer`, the same way. */
export function ViewerDemo() {
  const url = useExampleFeed();
  const { on, controls, props } = useOptions(VIEWER);
  const [picked, setPicked] = useState<Feed['videos'][number] | null>(null);
  if (!url) return <p className="quiet">Loading…</p>;
  return (
    <Shown controls={controls} code={`<FeedViewer\n  url="${url}"\n  onSelect={setSelected}${props}\n/>`}>
      <FeedViewer url={url} pageSize={3} selectedId={picked?.guid} onSelect={({ video }) => setPicked(video)} {...on} />
      <p className="quiet" role="status">{picked ? `You picked “${picked.meta.title}”. What happens then is up to your site.` : 'Pick a video.'}</p>
    </Shown>
  );
}

/** Uses the component's own words for why there's nothing to play. */
const Missing = ({ url }: { url: string }) => <FeedViewer url={url} filter={() => false} />;
