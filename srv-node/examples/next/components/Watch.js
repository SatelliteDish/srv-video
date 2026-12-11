'use client';
import { smart, VideoPlayer } from '@srv-video/react';
import { useRouter } from 'next/navigation';

/** One video on its own page. Picking a suggestion goes to that video's page. */
export function Watch(props) {
  const router = useRouter();
  return (
    <VideoPlayer
      {...props}
      allowDownload
      autoPlayNext
      recommendationAlgorithm={smart}
      // Videos suggested from other feeds would need somewhere else to go. This site doesn't suggest any.
      onSelect={({ video }) => router.push(`/watch/${encodeURIComponent(video.guid)}?play`)}
    />
  );
}
