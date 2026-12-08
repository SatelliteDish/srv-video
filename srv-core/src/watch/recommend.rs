//! Recommendations: what to watch next, built locally from what creators recommend.
//!
//! Creators link related feeds (on their feed) and related videos (on each video). Starting
//! from the video being watched, feeds are grouped by how far away they are:
//! - D0: the current feed
//! - D1: the feeds you follow, and the current feed's related feeds
//! - D(k+1): the related feeds of D(k) not seen yet ("recommendations of recommendations")
//!
//! Videos "match" when they share a tag with the current video. Tiers then go:
//! - T0: the video's own related videos, and matching videos from D0
//! - Tk: matching videos from Dk, and the rest of D(k-1)
//!
//! Without a current video (the home page, [`Recommender::home`]), there is no D0 and every
//! video counts as matching, so the tiers are simply the feeds you follow, then the feeds they
//! recommend, and so on.
//!
//! [`Explorer`] walks the same graph for feeds rather than videos: the sidebar's "Explore".
//!
//! Tiers are shuffled, and handed out in capped chunks: each chunk takes a few fresh picks
//! from its tier plus some left over from earlier tiers, so a big tier never blocks the ones
//! after it. Feeds are only fetched once a tier needs them, and cached on disk (see
//! [`super::fetch`]).
use futures_util::{StreamExt as _, stream};
use rand::{SeedableRng as _, rngs::StdRng, seq::SliceRandom as _};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use super::fetch;
use crate::{
    Error,
    feed::{Feed, VideoPost, VideoRef},
    unix_now,
};

/// Fresh picks per chunk from its own tier.
const FRESH_PER_CHUNK: usize = 8;
/// Leftover picks per chunk from earlier tiers, at least.
const LEFTOVER_PER_CHUNK: usize = 4;
/// Items per chunk, at most: when a tier runs dry, leftovers fill the rest.
const CHUNK: usize = FRESH_PER_CHUNK + LEFTOVER_PER_CHUNK;
/// [`Recommender::next_page`] returns at least this many, while there are any.
pub const PAGE: usize = 12;
/// Feeds fetched per distance, at most.
const MAX_FEEDS_PER_LEVEL: usize = 60;
/// Feeds fetched at once.
const CONCURRENT_FETCHES: usize = 8;
/// A cached feed younger than this is used without fetching.
const FRESH_FOR_SECS: u64 = 60 * 60;

/// A video to suggest, with the feed it's in.
#[derive(Debug, Clone)]
pub struct Recommendation {
    pub feed_url: String,
    pub feed: Arc<Feed>,
    pub post: VideoPost,
    /// How far out it came from (0 is closest).
    pub tier: usize,
}

/// Identifies a video across feeds: its feed and guid (or, without a guid, its stream URL).
fn key(feed_url: &str, post: &VideoPost) -> (String, String) {
    let id = post.guid.clone().or_else(|| post.src_set.first().map(|s| s.url.clone())).unwrap_or_default();
    (feed_url.to_string(), id)
}

fn tags(post: &VideoPost) -> HashSet<String> {
    post.meta.tags.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect()
}

/// The ordering logic, separate from fetching so it can be tested without a network.
#[derive(Debug)]
pub struct Planner {
    tags: HashSet<String>,
    /// No current video to match against: every video matches.
    match_all: bool,
    /// A fetched level came back empty, so there are no feeds further out.
    ended: bool,
    /// Videos already placed in a tier (or the current one).
    seen: HashSet<(String, String)>,
    /// The creator's related videos, resolved.
    explicit: Vec<(String, Arc<Feed>, VideoPost)>,
    /// Feeds by distance.
    levels: Vec<Vec<(String, Arc<Feed>)>>,
    /// Shuffled, not yet shown, by tier.
    tiers: Vec<Vec<Recommendation>>,
    next_chunk: usize,
    rng: StdRng,
}

impl Planner {
    /// Starts from `video` in `feed`. `seed` fixes the shuffle, so paging is stable.
    pub fn new(feed_url: &str, feed: Arc<Feed>, video: &VideoPost, seed: u64) -> Self {
        Self {
            tags: tags(video),
            match_all: false,
            ended: false,
            seen: HashSet::from([key(feed_url, video)]),
            explicit: Vec::new(),
            levels: vec![vec![(feed_url.to_string(), feed)]],
            tiers: Vec::new(),
            next_chunk: 0,
            rng: StdRng::seed_from_u64(seed),
        }
    }

    /// Starts with no current video: for the home page.
    pub fn home(seed: u64) -> Self {
        Self {
            tags: HashSet::new(),
            match_all: true,
            ended: false,
            seen: HashSet::new(),
            explicit: Vec::new(),
            levels: vec![Vec::new()],
            tiers: Vec::new(),
            next_chunk: 0,
            rng: StdRng::seed_from_u64(seed),
        }
    }

    /// Adds the creator's related videos (resolved to their feeds). Call before the first
    /// chunk.
    pub fn set_explicit(&mut self, videos: Vec<(String, Arc<Feed>, VideoPost)>) {
        self.explicit = videos;
    }

    /// Feed URLs already at some distance.
    pub fn known_feeds(&self) -> HashSet<&str> {
        self.levels.iter().flatten().map(|(url, _)| url.as_str()).collect()
    }

    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    pub fn level(&self, k: usize) -> &[(String, Arc<Feed>)] {
        self.levels.get(k).map_or(&[], Vec::as_slice)
    }

    /// Adds the next distance of feeds. An empty one means the graph has ended.
    pub fn push_level(&mut self, feeds: Vec<(String, Arc<Feed>)>) {
        self.ended |= feeds.is_empty();
        self.levels.push(feeds);
    }

    pub fn has_ended(&self) -> bool {
        self.ended
    }

    fn matches(&self, post: &VideoPost) -> bool {
        self.match_all || !self.tags.is_disjoint(&tags(post))
    }

    /// Builds tier `k` from what's known. Needs levels up to `k` (missing ones count as empty).
    /// The creator's own related videos lead tier 0 (in random order), so they always make
    /// the first chunk however big the tier is.
    fn build_tier(&mut self, k: usize) {
        let mut tier = Vec::new();
        if k == 0 {
            for (feed_url, feed, post) in self.explicit.clone() {
                if self.seen.insert(key(&feed_url, &post)) {
                    tier.push(Recommendation { feed_url, feed, post, tier: 0 });
                }
            }
            tier.shuffle(&mut self.rng);
        }
        let first_shuffled = tier.len();
        let mut candidates: Vec<(String, Arc<Feed>, VideoPost)> = Vec::new();
        for (url, feed) in self.level(k) {
            candidates.extend(feed.videos.iter().filter(|p| self.matches(p)).map(|p| (url.clone(), feed.clone(), p.clone())));
        }
        if k > 0 {
            for (url, feed) in self.level(k - 1) {
                candidates.extend(feed.videos.iter().filter(|p| !self.matches(p)).map(|p| (url.clone(), feed.clone(), p.clone())));
            }
        }
        for (feed_url, feed, post) in candidates {
            if self.seen.insert(key(&feed_url, &post)) {
                tier.push(Recommendation { feed_url, feed, post, tier: k });
            }
        }
        tier[first_shuffled..].shuffle(&mut self.rng);
        self.tiers.push(tier);
    }

    /// The tier the next chunk draws from. Fetch levels up to it before [`next_chunk`].
    pub fn next_tier(&self) -> usize {
        self.next_chunk
    }

    /// Whether everything reachable has been handed out: no tier has anything left, and the
    /// last level found no new feeds (so later tiers would be empty too).
    pub fn is_done(&self) -> bool {
        // With L levels, the last empty, tiers past L-1 can only draw on empty levels.
        self.ended && self.tiers.len() >= self.levels.len() && self.tiers.iter().all(Vec::is_empty)
    }

    /// The next chunk: fresh picks from its tier, then leftovers from earlier tiers (oldest
    /// first), shuffled together. Empty only once [`is_done`](Self::is_done).
    pub fn next_chunk(&mut self) -> Vec<Recommendation> {
        let k = self.next_chunk;
        while self.tiers.len() <= k {
            self.build_tier(self.tiers.len());
        }
        self.next_chunk += 1;

        let fresh_n = FRESH_PER_CHUNK.min(self.tiers[k].len());
        let mut chunk: Vec<_> = self.tiers[k].drain(..fresh_n).collect();
        let mut room = (CHUNK - chunk.len()).max(LEFTOVER_PER_CHUNK);
        for tier in self.tiers[..k].iter_mut() {
            let n = room.min(tier.len());
            chunk.extend(tier.drain(..n));
            room -= n;
            if room == 0 {
                break;
            }
        }
        chunk.shuffle(&mut self.rng);
        chunk
    }
}

/// Fetches feeds for recommendations: from the cache when it's fresh enough, otherwise from
/// the network (falling back to a stale copy). Feeds that fail are skipped, and not retried
/// this session.
#[derive(Debug, Default)]
struct FeedSource {
    failed: HashSet<String>,
}

impl FeedSource {
    async fn get(url: String, max_age: u64) -> (String, Option<Arc<Feed>>) {
        let cached = fetch::cached(&url).ok().flatten();
        if let Some(c) = &cached
            && unix_now().saturating_sub(c.fetched_at) < max_age
        {
            return (url, Some(Arc::new(c.feed.clone())));
        }
        let feed = match fetch::fetch_feed(&url).await {
            Ok(feed) => Some(feed),
            // Private feeds can't be suggested to people who can't see them.
            Err(Error::Unauthorized(_) | Error::Forbidden(_)) => None,
            Err(_) => cached.map(|c| c.feed),
        };
        (url, feed.map(Arc::new))
    }

    /// Fetches `urls`, a few at a time, keeping the ones that worked, in the given order.
    async fn get_all(&mut self, urls: Vec<String>, max_age: u64) -> Vec<(String, Arc<Feed>)> {
        let urls: Vec<_> = urls.into_iter().filter(|u| !self.failed.contains(u)).collect();
        let mut got: HashMap<String, Arc<Feed>> = HashMap::new();
        let mut results = stream::iter(urls.clone()).map(|u| Self::get(u, max_age)).buffer_unordered(CONCURRENT_FETCHES);
        while let Some((url, feed)) = results.next().await {
            match feed {
                Some(feed) => {
                    got.insert(url, feed);
                }
                None => {
                    self.failed.insert(url);
                }
            }
        }
        urls.into_iter().filter_map(|u| got.remove(&u).map(|f| (u, f))).collect()
    }
}

/// Unique feed URLs from `urls`, skipping `known`, at most [`MAX_FEEDS_PER_LEVEL`].
fn new_feeds<'a>(urls: impl IntoIterator<Item = &'a String>, known: &HashSet<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in urls {
        if !known.contains(url.as_str()) && !out.contains(url) && crate::feed::reference::is_web_url(url) {
            out.push(url.clone());
            if out.len() == MAX_FEEDS_PER_LEVEL {
                break;
            }
        }
    }
    out
}

/// Recommendations for one video, page by page. Cheap to create; feeds are fetched as pages
/// need them.
#[derive(Debug)]
pub struct Recommender {
    planner: Planner,
    followed: Vec<String>,
    related_videos: Vec<String>,
    source: FeedSource,
    started: bool,
}

impl Recommender {
    /// For `video` in the feed at `feed_url`, given the feeds you follow. `seed` fixes the
    /// shuffle (pick a new one each time a video is opened).
    pub fn new(feed_url: &str, feed: Arc<Feed>, video: &VideoPost, followed: Vec<String>, seed: u64) -> Self {
        Self {
            planner: Planner::new(feed_url, feed, video, seed),
            followed,
            related_videos: video.meta.related.clone(),
            source: FeedSource::default(),
            started: false,
        }
    }

    /// Recommendations for the home page: the feeds you follow, then what they recommend.
    pub fn home(followed: Vec<String>, seed: u64) -> Self {
        Self { planner: Planner::home(seed), followed, related_videos: Vec::new(), source: FeedSource::default(), started: false }
    }

    /// Resolves the creator's related videos (`feed#guid` links) by fetching their feeds.
    async fn resolve_related(&mut self) {
        let refs: Vec<VideoRef> = self.related_videos.iter().filter_map(|r| VideoRef::parse(r).ok()).collect();
        let urls: Vec<String> = refs.iter().map(|r| r.feed_url.clone()).collect::<HashSet<_>>().into_iter().collect();
        let mut feeds: HashMap<String, Arc<Feed>> = self.source.get_all(urls, FRESH_FOR_SECS).await.into_iter().collect();
        if let Some((url, feed)) = self.planner.level(0).first() {
            feeds.insert(url.clone(), feed.clone());
        }
        let explicit = refs
            .into_iter()
            .filter_map(|r| {
                let feed = feeds.get(&r.feed_url)?;
                let post = feed.videos.iter().find(|p| p.guid.as_deref() == Some(r.guid.as_str()))?.clone();
                Some((r.feed_url, feed.clone(), post))
            })
            .collect();
        self.planner.set_explicit(explicit);
    }

    /// Fetches the next distance of feeds. Returns false if there was nothing new.
    async fn grow(&mut self) -> bool {
        let k = self.planner.levels();
        let known = self.planner.known_feeds();
        let urls = if k == 1 {
            let current_related = self.planner.level(0).iter().flat_map(|(_, f)| f.related.iter());
            new_feeds(self.followed.iter().chain(current_related), &known)
        } else {
            new_feeds(self.planner.level(k - 1).iter().flat_map(|(_, f)| f.related.iter()), &known)
        };
        let level = if urls.is_empty() { Vec::new() } else { self.source.get_all(urls, FRESH_FOR_SECS).await };
        let grew = !level.is_empty();
        self.planner.push_level(level);
        grew
    }

    /// Makes sure the levels the next chunk needs are fetched (and one more, so the following
    /// page is quick), stopping once the graph runs out.
    async fn prepare(&mut self, ahead: usize) {
        if !self.started {
            self.started = true;
            self.resolve_related().await;
        }
        let want = self.planner.next_tier() + ahead;
        while self.planner.levels() <= want && !self.planner.has_ended() {
            self.grow().await;
        }
    }

    /// The next page: at least [`PAGE`] recommendations while there are any. Empty when
    /// everything reachable has been shown.
    pub async fn next_page(&mut self) -> Vec<Recommendation> {
        let mut page = Vec::new();
        // Each chunk can come up short (or empty, while the graph still grows); a bounded
        // number of tries keeps a sparse graph from looping.
        for _ in 0..64 {
            if page.len() >= PAGE || self.is_done() {
                break;
            }
            self.prepare(0).await;
            page.extend(self.planner.next_chunk());
        }
        page
    }

    /// Fetches the feeds the next page will need, so it's ready when asked for.
    pub async fn preload(&mut self) {
        self.prepare(1).await;
    }

    pub fn is_done(&self) -> bool {
        self.planner.is_done()
    }
}

/// A feed suggested in "Explore".
#[derive(Debug, Clone)]
pub struct ExploreFeed {
    pub url: String,
    pub feed: Arc<Feed>,
    /// How many feeds one step closer recommend it.
    pub recommended_by: usize,
    /// 2 for feeds the feeds you follow recommend, 3 for what those recommend, and so on.
    pub distance: usize,
}

/// The feeds `frontier` recommends that aren't `known`: most-recommended first, then in the
/// order they were found. At most [`MAX_FEEDS_PER_LEVEL`].
fn rank_candidates(frontier: &[Arc<Feed>], known: &HashSet<String>) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for feed in frontier {
        let mut once = HashSet::new();
        for url in feed.related.iter().filter(|u| once.insert(*u)) {
            if known.contains(url) || !crate::feed::reference::is_web_url(url) {
                continue;
            }
            match counts.iter_mut().find(|(u, _)| u == url) {
                Some((_, n)) => *n += 1,
                None => counts.push((url.clone(), 1)),
            }
        }
    }
    // Stable, so ties keep the order they were found in.
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    counts.truncate(MAX_FEEDS_PER_LEVEL);
    counts
}

/// Feeds to explore, page by page: the ones the feeds you follow recommend, then the ones
/// those recommend, and so on outward. Feeds you follow are never suggested.
#[derive(Debug)]
pub struct Explorer {
    followed: Vec<String>,
    source: FeedSource,
    known: HashSet<String>,
    /// The last level reached: its feeds' related feeds are the next level.
    frontier: Vec<Arc<Feed>>,
    queue: std::collections::VecDeque<ExploreFeed>,
    distance: usize,
    started: bool,
    ended: bool,
}

impl Explorer {
    pub fn new(followed: Vec<String>) -> Self {
        Self {
            known: followed.iter().cloned().collect(),
            followed,
            source: FeedSource::default(),
            frontier: Vec::new(),
            queue: Default::default(),
            distance: 1,
            started: false,
            ended: false,
        }
    }

    /// Fetches the next level out.
    async fn grow(&mut self) {
        if !self.started {
            self.started = true;
            let followed = new_feeds(&self.followed, &HashSet::new());
            self.frontier = self.source.get_all(followed, FRESH_FOR_SECS).await.into_iter().map(|(_, f)| f).collect();
        }
        let ranked = rank_candidates(&self.frontier, &self.known);
        self.known.extend(ranked.iter().map(|(u, _)| u.clone()));
        let counts: HashMap<String, usize> = ranked.iter().cloned().collect();
        let fetched = self.source.get_all(ranked.into_iter().map(|(u, _)| u).collect(), FRESH_FOR_SECS).await;
        self.distance += 1;
        self.ended = fetched.is_empty();
        self.frontier = fetched.iter().map(|(_, f)| f.clone()).collect();
        let distance = self.distance;
        self.queue.extend(fetched.into_iter().map(|(url, feed)| ExploreFeed {
            recommended_by: counts.get(&url).copied().unwrap_or(1),
            url,
            feed,
            distance,
        }));
    }

    /// Up to `n` more feeds. Empty once there are none left.
    pub async fn next_page(&mut self, n: usize) -> Vec<ExploreFeed> {
        while self.queue.len() < n && !self.ended {
            self.grow().await;
        }
        let n = n.min(self.queue.len());
        self.queue.drain(..n).collect()
    }

    pub fn is_done(&self) -> bool {
        self.ended && self.queue.is_empty()
    }
}

/// Refreshes the cached copies of the feeds you follow and the feeds they recommend, so
/// recommendations are quick. Meant to run in the background now and then.
pub async fn warm(followed: Vec<String>) {
    const WARM_AGE: u64 = 30 * 60;
    let mut source = FeedSource::default();
    let first = source.get_all(new_feeds(&followed, &HashSet::new()), WARM_AGE).await;
    let known: HashSet<&str> = first.iter().map(|(u, _)| u.as_str()).collect();
    let second = new_feeds(first.iter().flat_map(|(_, f)| f.related.iter()), &known);
    source.get_all(second, WARM_AGE).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{VideoMetadata, VideoSource};

    fn post(guid: &str, tags: &[&str]) -> VideoPost {
        VideoPost {
            guid: Some(guid.into()),
            meta: VideoMetadata { title: guid.into(), tags: tags.iter().map(|t| t.to_string()).collect(), ..Default::default() },
            comment_url: None,
            rating_url: None,
            views_url: None,
            src_set: vec![VideoSource { url: format!("https://x/{guid}"), mime: "video/mp4".into(), dimensions: None }],
        }
    }

    fn feed(videos: Vec<VideoPost>) -> Arc<Feed> {
        let key = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 512).unwrap().to_public_key();
        Arc::new(Feed { videos, ..Feed::new("f".into(), key) })
    }

    fn ids(chunk: &[Recommendation]) -> HashSet<String> {
        chunk.iter().map(|r| r.post.guid.clone().unwrap()).collect()
    }

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// Current feed "a" (video a0 tagged cats), a followed feed "b", and "c" two steps out.
    fn planner(seed: u64) -> Planner {
        let current = post("a0", &["Cats"]);
        let a = feed(vec![current.clone(), post("a1", &["cats"]), post("a2", &["dogs"])]);
        let mut p = Planner::new("a", a, &current, seed);
        let b = feed(vec![post("b1", &["cats", "x"]), post("b2", &["dogs"])]);
        p.set_explicit(vec![("b".into(), b.clone(), post("b2", &["dogs"]))]);
        p.push_level(vec![("b".into(), b)]);
        p.push_level(vec![("c".into(), feed(vec![post("c1", &["CATS"]), post("c2", &[])]))]);
        p.push_level(Vec::new());
        p
    }

    #[test]
    fn tiers_follow_distance_and_tags() {
        let mut p = planner(1);
        // T0: the related video and matching videos from the current feed (not itself).
        assert_eq!(ids(&p.next_chunk()), set(&["b2", "a1"]));
        // T1: matching from the followed feed, the rest of the current feed. b2 was shown.
        assert_eq!(ids(&p.next_chunk()), set(&["b1", "a2"]));
        // T2: matching from two steps out (none left from b).
        assert_eq!(ids(&p.next_chunk()), set(&["c1"]));
        // T3: the rest of c.
        assert_eq!(ids(&p.next_chunk()), set(&["c2"]));
        assert!(p.next_chunk().is_empty());
        assert!(p.is_done());
    }

    #[test]
    fn big_tiers_dont_block_later_ones() {
        let current = post("cur", &["t"]);
        let many: Vec<_> = (0..30).map(|i| post(&format!("a{i}"), &["t"])).collect();
        let mut p = Planner::new("a", feed([vec![current.clone()], many].concat()), &current, 7);
        p.push_level(vec![("b".into(), feed(vec![post("b1", &["t"]), post("b2", &["t"])]))]);
        p.push_level(Vec::new());

        let first = p.next_chunk();
        assert_eq!(first.len(), FRESH_PER_CHUNK);
        // The next chunk already reaches the followed feed, plus leftovers of the big tier.
        let second = ids(&p.next_chunk());
        assert!(second.contains("b1") && second.contains("b2"), "{second:?}");
        assert_eq!(second.len(), 2 + (CHUNK - 2));
        // Everything shows up eventually, once each.
        let mut all = ids(&first);
        all.extend(second);
        while !p.is_done() {
            let chunk = p.next_chunk();
            for id in ids(&chunk) {
                assert!(all.insert(id), "shown twice");
            }
        }
        assert_eq!(all.len(), 32);
    }

    #[test]
    fn the_creators_picks_come_first() {
        let current = post("cur", &["t"]);
        let many: Vec<_> = (0..40).map(|i| post(&format!("a{i}"), &["t"])).collect();
        for seed in 0..10 {
            let mut p = Planner::new("a", feed([vec![current.clone()], many.clone()].concat()), &current, seed);
            let other = feed(vec![post("pick1", &[]), post("pick2", &[])]);
            p.set_explicit(vec![("o".into(), other.clone(), post("pick1", &[])), ("o".into(), other, post("pick2", &[]))]);
            let first = ids(&p.next_chunk());
            assert!(first.contains("pick1") && first.contains("pick2"), "seed {seed}: {first:?}");
        }
    }

    #[test]
    fn order_is_random_but_stable_for_a_seed() {
        let order = |seed| {
            let mut p = planner(seed);
            let mut out = Vec::new();
            while !p.is_done() {
                out.extend(p.next_chunk().into_iter().map(|r| r.post.guid.unwrap()));
            }
            out
        };
        assert_eq!(order(3), order(3));
        assert!((0..20).any(|s| order(s) != order(3)), "different seeds give different orders");
    }

    #[test]
    fn home_pages_go_outward_from_what_you_follow() {
        let mut p = Planner::home(1);
        p.push_level(vec![("b".into(), feed(vec![post("b1", &["x"]), post("b2", &[])]))]);
        p.push_level(vec![("c".into(), feed(vec![post("c1", &[])]))]);
        p.push_level(Vec::new());
        let mut tiers = Vec::new();
        while !p.is_done() {
            for r in p.next_chunk() {
                tiers.push((r.tier, r.post.guid.unwrap()));
            }
        }
        tiers.sort();
        assert_eq!(tiers, [(1, "b1".into()), (1, "b2".into()), (2, "c1".into())]);
    }

    #[test]
    fn explore_ranks_the_most_recommended_first() {
        let with_related = |urls: &[&str]| {
            let key = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 512).unwrap().to_public_key();
            Arc::new(Feed { related: urls.iter().map(|u| u.to_string()).collect(), ..Feed::new("f".into(), key) })
        };
        let frontier = [
            with_related(&["https://x/1.xml", "https://x/2.xml", "https://x/2.xml"]),
            with_related(&["https://x/2.xml", "https://x/followed.xml", "not a url"]),
        ];
        let known = HashSet::from(["https://x/followed.xml".to_string()]);
        let ranked = rank_candidates(&frontier, &known);
        assert_eq!(ranked, [("https://x/2.xml".to_string(), 2), ("https://x/1.xml".to_string(), 1)]);
    }

    #[test]
    fn new_feeds_skips_known_duplicates_and_non_web() {
        let known = HashSet::from(["https://a/f.xml"]);
        let urls: Vec<String> = ["https://a/f.xml", "https://b/f.xml", "https://b/f.xml", "youtube.com/x", "http://c/f.xml"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(new_feeds(&urls, &known), ["https://b/f.xml", "http://c/f.xml"]);
    }
}
