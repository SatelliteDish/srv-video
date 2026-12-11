import { Redirect, Stack } from 'expo-router';
import { RotateCw, Rss } from 'lucide-react-native';
import { useMemo } from 'react';
import { FlatList, useWindowDimensions, View } from 'react-native';

import { useTheme } from '../../src/theme/ThemeProvider';
import { Button, EmptyState, Heading, IconButton, Loading, Subtle } from '../../src/ui/kit';
import { useUi } from '../../src/ui/mode';
import { feedProvider } from '../../src/watch/feeds';
import { useFollows } from '../../src/watch/follows';
import { Recommender } from '../../src/watch/recommend';
import { UrlBar } from '../../src/watch/UrlBar';
import { useRecommendations } from '../../src/watch/useRecommendations';
import { RecommendationCard, useOpenVideo } from '../../src/watch/VideoCards';

export default function Home() {
  const t = useTheme();
  const mode = useUi((s) => s.mode);
  const follows = useFollows((s) => s.follows);
  const refreshDiscovery = useUi((s) => s.refreshDiscovery);
  const urls = useMemo(() => follows.map((f) => f.url), [follows]);
  const openVideo = useOpenVideo();
  const { width } = useWindowDimensions();
  const columns = Math.max(1, Math.floor((width - t.spacing.lg) / 330));
  const { items, loading, done, nextPage, restart } = useRecommendations(
    urls.length ? (seed, followed) => Recommender.home(followed, seed, feedProvider) : null, urls, urls.join('\n'),
  );
  if (mode === 'host') return <Redirect href="/host/videos" />;

  return (
    <View style={{ flex: 1 }}>
      <Stack.Screen options={{ title: 'Home' }} />
      <UrlBar />
      <FlatList
        key={columns}
        data={items}
        numColumns={columns}
        keyExtractor={(r) => `${r.feedUrl}#${r.post.guid ?? r.post.sources[0]?.url}`}
        contentContainerStyle={{ padding: t.spacing.md, gap: t.spacing.md, flexGrow: 1 }}
        columnWrapperStyle={columns > 1 ? { gap: t.spacing.md } : undefined}
        ListHeaderComponent={urls.length ? (
          <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
            <Heading>Recommended</Heading>
            <IconButton icon={RotateCw} label="Refresh" onPress={() => { restart(); refreshDiscovery(); }} />
          </View>
        ) : undefined}
        renderItem={({ item }) => (
          <RecommendationCard post={item.post} feedTitle={item.feed.title} membersOnly={item.feed.access !== 'public'} onPress={() => openVideo(item.feedUrl, item.post)} />
        )}
        ListEmptyComponent={
          urls.length === 0
            ? <EmptyState icon={Rss} message="Paste a feed's URL above to start watching" hint="Anyone hosting with srv can give you a link to their feed." />
            : loading ? <Loading message="Finding videos…" /> : <EmptyState icon={Rss} message="Nothing to suggest yet" hint="Follow a feed that has videos, and they'll show up here." />
        }
        ListFooterComponent={items.length > 0 ? (
          loading ? <Loading /> : done ? <Subtle style={{ textAlign: 'center', padding: t.spacing.md }}>That's everything for now</Subtle> : <Button label="Load more" onPress={() => void nextPage()} />
        ) : undefined}
      />
    </View>
  );
}
