'use client';
import { FeedViewer, VideoPlayer, type SelectedVideo } from '@srv-video/react';
import { useRef, useState } from 'react';

import { useExampleFeed } from './settings.ts';

/** A feed, with whatever's picked playing above it. */
export function Feed() {
  const url = useExampleFeed();
  const top = useRef<HTMLDivElement>(null);
  const [selected, setSelected] = useState<SelectedVideo | null>(null);
  if (!url) return <p className="quiet">Loading…</p>;
  return (
    <div className="live" ref={top}>
      {selected && <VideoPlayer {...selected} autoPlay showTitle onSelect={setSelected} />}
      <FeedViewer
        url={url}
        pageSize={6}
        selectedId={selected?.video.guid}
        onSelect={(next) => { setSelected(next); top.current?.scrollIntoView({ block: 'start' }); }}
      />
      <p className="quiet">This is <a href={url}>an ordinary feed</a>. Paste its address into any srv app or RSS reader.</p>
    </div>
  );
}
