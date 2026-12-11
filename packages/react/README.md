# @srv-video/react

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

Shows srv videos and feeds on your own website, for people who don't have a srv app. There are two components, and they don't know about each other: `FeedViewer` is for picking a video, and `VideoPlayer` is for watching one.

```tsx
'use client';
import { FeedViewer, VideoPlayer, type SelectedVideo } from '@srv-video/react';
import '@srv-video/react/styles.css';
import { useState } from 'react';

const FEED = 'https://videos.example/feeds/cats.xml';

export function Videos() {
  const [selected, setSelected] = useState<SelectedVideo | null>(null);
  return (
    <>
      {selected && <VideoPlayer {...selected} onSelect={setSelected} />}
      <FeedViewer url={FEED} selectedId={selected?.video.guid} onSelect={setSelected} />
    </>
  );
}
```

That keeps the feed below the player. To swap one for the other, show whichever you want from the same state. For a single video, all you need is its link: `<VideoPlayer src="https://videos.example/feeds/cats.xml#a1B2c3" />`.

The host can be anywhere: hosts let any site show what a logged-out viewer can see. An address on the same site can start with `/`. `packages/node/examples/next` is a whole site built with this.

It isn't on npm yet. Build it here with `pnpm install && pnpm build`, then install it by its path.

## FeedViewer

A grid of videos. It never plays them.

| Prop | Default | What it does |
|---|---|---|
| `url` | | The feed |
| `initialFeed` | | The whole feed, if a server already loaded it |
| `onSelect` | | Called with `{ video, feedUrl, access }`, which is what `VideoPlayer` takes |
| `selectedId` | | The `guid` of the video to mark as current |
| `hrefFor` | | Makes cards links. With `onSelect` too, the link is for opening a new tab |
| `filter` | | `(video, index) => boolean`, to show only some videos |
| `pageSize` | 12 | How many to show before "Show more" |
| `showHeader` | off | The feed's picture and title |
| `showDescriptions` | off | Descriptions, of videos and in the header |
| `renderCard` | | `(video, { selected, locked }) => …`, replacing what's inside a card |

## VideoPlayer

The browser's own video controls, with a row of small ones below.

| Prop | Default | What it does |
|---|---|---|
| `src` | | A link to a video |
| `video`, `feedUrl`, `access` | | Or one that's already loaded, as `onSelect` gives |
| `allowDownload` | off | A button that saves the original. Leaving it off only removes the button: anyone who can watch a video can save it |
| `showCounts` | on | Views and likes |
| `showQuality` | on | A menu of sizes, if there are any |
| `showCopyLink` | on | Copies the link for a srv app |
| `showTitle`, `showDescription` | off | Text below the video |
| `showSuggestions` | on | What to watch next, once it ends |
| `autoPlayNext` | off | Plays the first suggestion after 5 seconds, unless it's cancelled |
| `autoPlay`, `muted` | off | Starts *this* video by itself. Browsers often only allow that when muted |
| `onPlay`, `onEnded`, `onError` | | |

A view is counted when someone first presses play, not when the page opens.

### Suggestions

When a video ends, the player offers others from the same feed. `suggested` adds more, as links to videos or to whole feeds:

```tsx
<VideoPlayer {...selected} suggested={['https://other.example/feeds/birds.xml']} recommendationAlgorithm={smart} />
```

| Prop | Default | What it does |
|---|---|---|
| `suggested` | | Links to add. The newest 50 videos of a feed are used, and at most 10 feeds |
| `recommendationAlgorithm` | `newest` | How to order them |
| `maxSuggestions` | 6 | |
| `onSelect` | | Called with what's picked, or what's next. Without it, the player changes to that video by itself |
| `renderSuggestion` | | Replaces how each one looks |

| Algorithm | Order |
|---|---|
| `newest` | Newest first |
| `following` | What was uploaded after this video, in order, then what came before. For a series |
| `byCategory` | Most tags in common first, then newest |
| `smart` | Up to 1 point for being uploaded close to this video (30 days apart is worth half), and up to 1 for how many of its tags match |

An algorithm is a function, `(current, candidates) => candidates`, so write your own to sort or leave things out. Define it outside your component, or it runs again on every render.

```ts
const suggestedFirst: RecommendationAlgorithm = (current, candidates) =>
  newest(current, candidates).sort((a, b) => Number(b.suggested) - Number(a.suggested));
```

The creator's own picks aren't loaded by default, as they can be on any host, and visitors' browsers would have to contact it. To include them, pass `suggested={video.meta.related}`.

`useSuggestions(selected, options)` gives the same list, for a column beside the player instead.

Browsers only show the video itself in full screen, so suggestions appear once someone leaves it. `autoPlayNext` works either way.

## Making it yours

- **CSS variables** for colours, corners, spacing and font. They're listed at the top of `styles.css`. Without any, colours come from the text around the component, so it suits light and dark pages.
- **`className`, `style` and `classNames`**, which takes a class for each part: `classNames={{ card: 'my-card', title: 'my-title' }}`. The built-in styles are in a CSS layer, so yours win. With Tailwind, put that layer in its place: `@layer theme, base, srv, components, utilities;`
- **No styles at all**, by not importing `styles.css`.
- **`labels`** replaces any of the words, such as for a translation. See `DEFAULT_LABELS`.
- **`renderStatus`** replaces the messages for `loading`, `empty`, `members-only`, `not-found` and `error`.
- **`useFeed(url)`** gives the feed itself, to build something else entirely.

Functions can't be passed from a server component, so with Next.js, props such as `onSelect` need to be in a client component of your own.

## On a server

`@srv-video/react/feed` has everything that doesn't need React: `fetchFeed`, `parseFeed`, `findVideo`, `videoLink` and the algorithms. Feeds are plain data, so a server component can load one and pass it on:

```tsx
import { fetchFeed } from '@srv-video/react/feed';

const feed = await fetchFeed(FEED, { init: { next: { revalidate: 60 } } });
return <Videos feed={feed} />;
```

## What to know

- **Members-only feeds can't be watched here.** That needs the viewer's private key, which doesn't belong on a website. The components say so, and offer the link for a srv app.
- **Content security policies** have to allow the host in `connect-src`, `img-src` and `media-src`, and `blob:` in `media-src` and `worker-src` for smaller sizes.
- **A page on HTTPS can't show a host on plain HTTP.** Browsers don't allow it.
- **Hosts using S3 without a CDN** need to let other sites read the bucket, or only the original size plays. See [Elsewhere](../../core/src/host/Storage.md#elsewhere).
- **Descriptions are plain text.** If you show one yourself, don't treat it as HTML, and check links with `isWebUrl`, as feeds can contain anything.

## How it's written

| File | What it does |
|---|---|
| `src/parse.ts`, `qualities.ts`, `url.ts` | The feed format, ported from `apps/mobile/src/protocol` |
| `src/load.ts` | Fetching, with limits, and the copy of each feed a page shares |
| `src/recommend.ts` | Gathering suggestions, and the algorithms |
| `src/playback.ts` | Choosing a source, changing quality, and what to try when one fails |
| `src/FeedViewer.tsx`, `VideoPlayer.tsx`, `hooks.ts` | The React parts |

- **The original plays first,** and other sizes are picked by hand, as in the other clients. There's no automatic quality because of [how segments are made](../../core/src/host/Transcoding.md#known-limits). `hls.js` is only fetched when a smaller size is needed.
- **A busy host is slow on purpose.** A segment can take 30 seconds to start, and then be refused for 5, so `playback.ts` waits far longer than `hls.js` would by default.
- **It's compiled with `tsc` alone**, so each file keeps its `'use client'`.

```bash
pnpm install
pnpm test    # compiles it first
```

The tests cover the logic, and what a server renders. Nothing automatic covers playing a video, so try changes to that in a browser, with `packages/node/examples/next` and a host on another port.
