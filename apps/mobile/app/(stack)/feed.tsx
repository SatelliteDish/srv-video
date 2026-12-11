import { useQueryClient } from '@tanstack/react-query';
import { useLocalSearchParams, useRouter } from 'expo-router';
import { ExternalLink, Film, Lock, Shield, UserRound } from 'lucide-react-native';
import { useEffect } from 'react';
import { Alert, FlatList, Linking, Text, useWindowDimensions, View } from 'react-native';

import { friendlyError } from '../../src/api/clients';
import { plural, truncate } from '../../src/protocol/format';
import { isWebUrl } from '../../src/protocol/url';
import { useTheme } from '../../src/theme/ThemeProvider';
import { Button, EmptyState, Heading, Loading, Notice, Row, Subtle } from '../../src/ui/kit';
import { useFeed } from '../../src/watch/feeds';
import { useFollows, type Follow } from '../../src/watch/follows';
import { FeedAvatar } from '../../src/watch/Thumb';
import { LoadError } from '../../src/watch/loadFeed';
import { UrlBar } from '../../src/watch/UrlBar';
import { GridCard, useOpenVideo } from '../../src/watch/VideoCards';

const MAX_CELL = 260;

export function confirmUnfollow(title: string, onConfirm: () => void) {
  Alert.alert('Unfollow?', `Stop following ${title}?`, [
    { text: 'Keep following', style: 'cancel' },
    { text: 'Unfollow', style: 'destructive', onPress: onConfirm },
  ]);
}

/** Locked-out feeds still show this, so a feed you lost access to can be unfollowed. */
function UnfollowFromLocked({ url, followed }: { url: string; followed: Follow | undefined }) {
  const unfollow = useFollows((s) => s.unfollow);
  if (!followed) return null;
  return <Button label="Unfollow" onPress={() => confirmUnfollow(followed.title, () => unfollow(url))} />;
}

export default function FeedPage() {
  const t = useTheme();
  const router = useRouter();
  const { url } = useLocalSearchParams<{ url: string }>();
  const query = useFeed(url ?? null);
  const queryClient = useQueryClient();
  const followed = useFollows((s) => s.follows.find((f) => f.url === url));
  const follow = useFollows((s) => s.follow);
  const unfollow = useFollows((s) => s.unfollow);
  const openVideo = useOpenVideo();
  const { width } = useWindowDimensions();
  const columns = Math.max(2, Math.ceil((width - t.spacing.lg * 2) / (MAX_CELL + t.spacing.lg)));
  const cell = (width - t.spacing.lg * 2 - t.spacing.lg * (columns - 1)) / columns;

  useEffect(() => { if (query.data && url) useFollows.getState().refresh(url, query.data.feed); }, [query.data, url]);

  const retry = () => void queryClient.invalidateQueries({ queryKey: ['feed', url] });

  let body;
  if (!url || !isWebUrl(url)) {
    body = <EmptyState icon={Film} message="That isn't a web address." />;
  } else if (query.isLoading) {
    body = <Loading message="Loading feed…" />;
  } else if (query.error) {
    const e = query.error;
    if (e instanceof LoadError && e.reason === 'sign-in') {
      body = <EmptyState icon={Shield} message="This feed is private" hint="It needs an account on its list." action={<Row><Button kind="primary" label="Choose an account" onPress={() => router.push('/accounts')} /><UnfollowFromLocked url={url} followed={followed} /></Row>} />;
    } else if (e instanceof LoadError && e.reason === 'not-listed') {
      body = <EmptyState icon={UserRound} message="This account isn't on the list" hint="Send the feed's owner your fingerprint, from your account page, or switch accounts." action={<Row><Button label="Choose an account" onPress={() => router.push('/accounts')} /><UnfollowFromLocked url={url} followed={followed} /></Row>} />;
    } else {
      body = <View style={{ padding: t.spacing.md, gap: t.spacing.md }}><Notice message={friendlyError(e)} /><Row><Button label="Try again" onPress={retry} /><UnfollowFromLocked url={url} followed={followed} /></Row></View>;
    }
  }

  const feed = query.data?.feed;
  return (
    <View style={{ flex: 1 }}>
      <UrlBar />
      {body ?? (feed ? (
        <FlatList
          key={columns}
          data={feed.videos}
          numColumns={columns}
          keyExtractor={(v, i) => v.guid ?? String(i)}
          contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg, flexGrow: 1 }}
          columnWrapperStyle={{ gap: t.spacing.lg }}
          refreshing={query.isRefetching}
          onRefresh={retry}
          ListHeaderComponent={
            <View style={{ gap: t.spacing.md }}>
              <Row style={{ gap: t.spacing.md, alignItems: 'flex-start' }}>
                <FeedAvatar url={feed.image} />
                <View style={{ flex: 1, gap: t.spacing.xs }}>
                  <Heading numberOfLines={2}>{feed.title}</Heading>
                  <Row style={{ flexWrap: 'wrap' }}>
                    <Subtle>{plural(feed.videos.length, 'video')}</Subtle>
                    {feed.access !== 'public' ? (
                      <Row style={{ gap: t.spacing.xs }}>
                        <Lock size={12} color={t.colors.warning} />
                        <Text style={{ color: t.colors.warning, fontSize: t.type.caption }}>{query.data?.member ? "Members only: you're a member" : 'Members only'}</Text>
                      </Row>
                    ) : null}
                  </Row>
                </View>
              </Row>
              {feed.description ? <Subtle>{truncate(feed.description, 500)}</Subtle> : null}
              <Row style={{ flexWrap: 'wrap' }}>
                {followed
                  ? <Button label="Following" onPress={() => confirmUnfollow(feed.title, () => unfollow(url!))} />
                  : <Button kind="primary" label="Follow" onPress={() => follow(url!, feed)} />}
                {isWebUrl(feed.link) ? <Button kind="text" icon={ExternalLink} label="Website" onPress={() => void Linking.openURL(feed.link)} /> : null}
              </Row>
            </View>
          }
          ListEmptyComponent={<EmptyState icon={Film} message="This feed has no videos yet" />}
          renderItem={({ item }) => <GridCard post={item} width={cell} onPress={() => openVideo(url!, item)} />}
        />
      ) : null)}
    </View>
  );
}
