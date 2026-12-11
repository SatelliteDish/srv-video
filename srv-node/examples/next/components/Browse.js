'use client';
import { FeedViewer, VideoPlayer } from '@srv-video/react';
import { useRef, useState } from 'react';

/** The whole feed, with whatever's picked playing above it. */
export function Browse({ url, feed }) {
  const [selected, setSelected] = useState(null);
  const top = useRef(null);
  const select = (next) => {
    setSelected(next);
    top.current.scrollIntoView({ block: 'start' });
  };
  return (
    <div className="browse" ref={top}>
      {selected && <VideoPlayer {...selected} autoPlay showTitle onSelect={setSelected} />}
      <FeedViewer
        url={url}
        initialFeed={feed}
        selectedId={selected?.video.guid}
        onSelect={select}
        // For opening one in a new tab, or before the page has finished loading.
        hrefFor={(video) => `/watch/${encodeURIComponent(video.guid)}`}
      />
    </div>
  );
}
