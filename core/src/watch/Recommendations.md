# Recommendations

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

`recommend.rs` builds "what to watch next" locally, from what creators link to. No server is involved beyond fetching feeds, and nothing is reported anywhere.

## The graph
Starting from the video being watched, feeds are grouped by distance:

- **D0:** the current feed
- **D1:** the feeds you follow, and the current feed's related feeds
- **D(k+1):** the related feeds of D(k) not seen yet

Videos "match" when they share a tag with the current video. Tiers then go:

- **T0:** the video's own related videos, and matching videos from D0
- **Tk:** matching videos from Dk, and the rest of D(k-1)

The home page (`Recommender::home`) has no current video, so there's no D0 and everything matches: the tiers are simply the feeds you follow, then what they recommend, and so on. `Explorer` walks the same graph for feeds rather than videos, for the sidebar's Explore.

## Handing them out
Tiers are shuffled and served in capped chunks: each takes fresh picks from its tier plus some left over from earlier tiers, so a big tier never blocks the ones after it. The constants at the top of the file set the chunk sizes and the per-level feed cap (`MAX_FEEDS_PER_LEVEL`), which matters because feeds are untrusted and could link to anything.

`Planner` holds the ordering logic apart from fetching, so it can be tested with no network. Feeds are only fetched once a tier needs them, and cached on disk (`fetch.rs`).

## Members-only feeds
Cached feeds have no access tokens. When a suggestion comes from a members-only feed, the GUI reloads that feed with the active account before opening the video, rather than playing from the cache.
