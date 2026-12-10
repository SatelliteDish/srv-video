import * as Clipboard from 'expo-clipboard';
import { useLocalSearchParams, useRouter } from 'expo-router';
import { Check, ChevronDown, ChevronRight, Lock, Share2 } from 'lucide-react-native';
import { useEffect, useMemo, useState } from 'react';
import { Linking, Pressable, ScrollView, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { friendlyError } from '../../src/api/clients';
import { useAccounts } from '../../src/accounts/store';
import { formatVideoRef, parseVideoRef } from '../../src/protocol/links';
import { findVideo, type Feed, type VideoPost } from '../../src/protocol/feed';
import { plural } from '../../src/protocol/format';
import { isWebUrl } from '../../src/protocol/url';
import { useTheme } from '../../src/theme/ThemeProvider';
import { Button, Chip, EmptyState, Heading, Loading, Notice, Row, Subtle, Title } from '../../src/ui/kit';
import { useUi } from '../../src/ui/mode';
import { Comments, useNeedAccount, Votes } from '../../src/watch/Comments';
import { downloadId, masterSource, useDownloads } from '../../src/watch/downloads';
import { feedProvider, useFeed } from '../../src/watch/feeds';
import { useFollows } from '../../src/watch/follows';
import { canPlay, Player, type DownloadState } from '../../src/watch/Player';
import { Recommender } from '../../src/watch/recommend';
import { ownerFingerprint, useSocial } from '../../src/watch/social';
import { useRecommendations } from '../../src/watch/useRecommendations';
import { RecommendationCard, useOpenVideo } from '../../src/watch/VideoCards';

function UpNext({ feedUrl, feed, post }: { feedUrl: string; feed: Feed; post: VideoPost }) {
  const t = useTheme();
  const [open, setOpen] = useState(true);
  const follows = useFollows((s) => s.follows);
  const urls = useMemo(() => follows.map((f) => f.url), [follows]);
  const openVideo = useOpenVideo();
  const Chevron = open ? ChevronDown : ChevronRight;
  const { items, loading, done, nextPage } = useRecommendations(
    (seed, followed) => Recommender.forVideo(feedUrl, feed, post, followed, seed, feedProvider), urls, `${feedUrl}#${post.guid}\n${urls.join('\n')}`,
  );
  return (
    <View style={{ gap: t.spacing.sm }}>
      <Pressable onPress={() => setOpen(!open)} accessibilityRole="button" accessibilityState={{ expanded: open }} style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.xs, minHeight: 44 }}>
        <Chevron size={18} color={t.colors.text} />
        <Title>Up next</Title>
      </Pressable>
      {open ? (
        <View style={{ gap: t.spacing.md }}>
          {items.map((r) => (
            <RecommendationCard key={`${r.feedUrl}#${r.post.guid}`} post={r.post} feedTitle={r.feed.title} membersOnly={r.feed.access !== 'public'} onPress={() => openVideo(r.feedUrl, r.post)} />
          ))}
          {loading ? <Loading /> : !done ? <Button label="Load more" onPress={() => void nextPage()} /> : items.length === 0 ? <Subtle>Nothing to suggest yet.</Subtle> : null}
        </View>
      ) : null}
    </View>
  );
}

function Details({ feedUrl, feed, post }: { feedUrl: string; feed: Feed; post: VideoPost }) {
  const t = useTheme();
  const router = useRouter();
  const needAccount = useNeedAccount();
  const social = useSocial(post);
  const fingerprint = useAccounts((s) => s.active?.fingerprint ?? null);
  const owner = useMemo(() => ownerFingerprint(feed), [feed]);
  const [copied, setCopied] = useState(false);
  const insets = useSafeAreaInsets();
  const references = Object.keys(post.meta.references).sort();
  const share = async () => {
    if (!post.guid) return;
    await Clipboard.setStringAsync(formatVideoRef({ feedUrl, guid: post.guid }));
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg, paddingBottom: insets.bottom + t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <View style={{ gap: t.spacing.xs }}>
        <Heading selectable>{post.meta.title}</Heading>
        <Pressable onPress={() => router.push({ pathname: '/feed', params: { url: feedUrl } })} accessibilityRole="link">
          <Subtle>from <Text style={{ color: t.colors.primary }}>{feed.title}</Text>{social.views !== null ? ` · ${plural(social.views, 'view')}` : ''}</Subtle>
        </Pressable>
      </View>
      <Row style={{ flexWrap: 'wrap' }}>
        {post.ratingUrl ? <Votes rating={social.rating} onVote={(v) => (fingerprint ? void social.vote(v) : needAccount())} /> : null}
        {post.guid ? <Button icon={copied ? Check : Share2} label={copied ? 'Link copied' : 'Share'} onPress={() => void share()} /> : null}
      </Row>
      {post.meta.tags.length ? <Row style={{ flexWrap: 'wrap', gap: t.spacing.xs }}>{post.meta.tags.map((tag) => <Chip key={tag} label={`#${tag}`} />)}</Row> : null}
      {post.meta.description ? <Text selectable style={{ color: t.colors.text, fontSize: t.type.body }}>{post.meta.description}</Text> : null}
      {references.map((title) => (
        <View key={title} style={{ gap: t.spacing.xs }}>
          <Title>{title}</Title>
          {post.meta.references[title].map((link) => (
            // Only web links open: feeds are untrusted.
            isWebUrl(link)
              ? <Pressable key={link} onPress={() => void Linking.openURL(link)} accessibilityRole="link"><Text style={{ color: t.colors.primary, fontSize: t.type.small }}>{link}</Text></Pressable>
              : <Subtle key={link}>{link}</Subtle>
          ))}
        </View>
      ))}
      <UpNext feedUrl={feedUrl} feed={feed} post={post} />
      {post.commentUrl ? <Comments social={social} canModerate={!!owner && owner === fingerprint} /> : null}
    </ScrollView>
  );
}

function LocalVideo({ id }: { id: string }) {
  const t = useTheme();
  const download = useDownloads((s) => s.downloads.find((d) => d.id === id));
  const fullscreen = useUi((s) => s.fullscreen);
  const setFullscreen = useUi((s) => s.setFullscreen);
  useEffect(() => () => setFullscreen(false), [setFullscreen]);
  if (!download) return <EmptyState icon={Lock} message="This download is gone" />;
  return (
    <View style={{ flex: 1 }}>
      <Player localUri={download.file} title={download.title} fullscreen={fullscreen} onFullscreenChange={setFullscreen} />
      {fullscreen ? null : (
        <View style={{ padding: t.spacing.lg, gap: t.spacing.xs }}>
          <Heading>{download.title}</Heading>
          <Subtle>from {download.feedTitle} · saved on this device</Subtle>
        </View>
      )}
    </View>
  );
}

function RemoteVideo({ link }: { link: string }) {
  const t = useTheme();
  const router = useRouter();
  const ref = parseVideoRef(link);
  const query = useFeed(ref?.feedUrl ?? null);
  const fullscreen = useUi((s) => s.fullscreen);
  const setFullscreen = useUi((s) => s.setFullscreen);
  useEffect(() => () => setFullscreen(false), [setFullscreen]);

  const feed = query.data?.feed;
  const post = feed && ref ? findVideo(feed, ref.guid) : undefined;
  const id = ref && post ? downloadId(ref.feedUrl, post) : null;
  const saved = useDownloads((s) => !!id && s.downloads.some((d) => d.id === id));
  const active = useDownloads((s) => (id ? s.active[id] : undefined));
  const downloadError = useDownloads((s) => (id ? s.errors[id] : undefined));
  const start = useDownloads((s) => s.start);
  const cancel = useDownloads((s) => s.cancel);

  if (!ref) return <EmptyState icon={Lock} message="That isn't a video link." />;
  if (query.isLoading) return <Loading message="Loading…" />;
  if (query.error) return <View style={{ padding: t.spacing.lg, gap: t.spacing.md }}><Notice message={friendlyError(query.error)} /><Button label="Open the feed" onPress={() => router.replace({ pathname: '/feed', params: { url: ref.feedUrl } })} /></View>;
  if (!feed || !post) return <EmptyState icon={Lock} message={`${feed?.title ?? 'That feed'} has no video "${ref.guid}"`} hint="It may have been removed." />;

  const locked = feed.access !== 'public' && !query.data?.member;
  if (locked) {
    return (
      <EmptyState icon={Lock} message={post.meta.title} hint="This video is for members of the feed."
        action={<Button kind="primary" label="Choose an account" onPress={() => router.push('/accounts')} />} />
    );
  }
  const playable = post.sources.length > 0 && canPlay(post.sources[0].mime);
  const master = masterSource(post);
  const state: DownloadState = !master ? 'hidden' : saved ? 'done' : active
    ? { percent: active.total > 0 ? Math.floor((active.received / active.total) * 100) : 0 } : 'none';
  return (
    <View style={{ flex: 1 }}>
      {playable ? (
        <Player
          key={link}
          sources={post.sources}
          title={post.meta.title}
          fullscreen={fullscreen}
          onFullscreenChange={setFullscreen}
          download={{
            state,
            onStart: () => void start(ref.feedUrl, feed, post),
            onCancel: () => { if (id) void cancel(id); },
            onOpen: () => router.push('/downloads'),
          }}
        />
      ) : <Notice message="This device can't play this video's format." />}
      {fullscreen ? null : (
        <View style={{ flex: 1 }}>
          {downloadError ? <View style={{ padding: t.spacing.sm }}><Notice message={`Download failed: ${downloadError}`} /></View> : null}
          <Details feedUrl={ref.feedUrl} feed={feed} post={post} />
        </View>
      )}
    </View>
  );
}

export default function VideoPage() {
  const { ref, download } = useLocalSearchParams<{ ref?: string; download?: string }>();
  // Local files open only from the Downloads screen, by id, never from a feed.
  return download ? <LocalVideo id={download} /> : <RemoteVideo link={ref ?? ''} />;
}
