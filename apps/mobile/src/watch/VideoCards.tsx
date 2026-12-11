import { useRouter } from 'expo-router';
import { Lock } from 'lucide-react-native';
import { Pressable, Text, View } from 'react-native';

import { formatVideoRef } from '../protocol/links';
import type { VideoPost } from '../protocol/feed';
import { truncate } from '../protocol/format';
import { useTheme } from '../theme/ThemeProvider';
import { Chip, Row, Subtle } from '../ui/kit';
import { Thumb } from './Thumb';

export function useOpenVideo() {
  const router = useRouter();
  return (feedUrl: string, post: VideoPost) => {
    if (post.guid) router.push({ pathname: '/video', params: { ref: formatVideoRef({ feedUrl, guid: post.guid }) } });
  };
}

/** In a feed's grid: thumbnail, title, up to four tags. */
export function GridCard({ post, onPress, width }: { post: VideoPost; onPress(): void; width: number }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} accessibilityRole="button" accessibilityLabel={post.meta.title}
      style={({ pressed }) => ({ width, gap: t.spacing.xs, opacity: pressed ? 0.7 : 1 })}>
      <Thumb url={post.meta.thumbnail} width="100%" />
      <Text numberOfLines={2} style={{ color: t.colors.text, fontSize: t.type.body, fontWeight: '600' }}>{truncate(post.meta.title, 60)}</Text>
      {post.meta.tags.length > 0 ? (
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: t.spacing.xs }}>
          {post.meta.tags.slice(0, 4).map((tag) => <Chip key={tag} label={`#${tag}`} />)}
        </View>
      ) : null}
    </Pressable>
  );
}

/** Home and Up next: thumbnail, title, feed, and a lock if it's members-only. */
export function RecommendationCard({ post, feedTitle, membersOnly, onPress }: { post: VideoPost; feedTitle: string; membersOnly: boolean; onPress(): void }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} accessibilityRole="button" accessibilityLabel={`${post.meta.title}, from ${feedTitle}`}
      style={({ pressed }) => ({ flexDirection: 'row', gap: t.spacing.md, opacity: pressed ? 0.7 : 1, flex: 1 })}>
      <Thumb url={post.meta.thumbnail} width={128} />
      <View style={{ flex: 1, gap: 2 }}>
        <Text numberOfLines={2} style={{ color: t.colors.text, fontSize: t.type.body, fontWeight: '600' }}>{truncate(post.meta.title, 60)}</Text>
        <Subtle numberOfLines={1}>{truncate(feedTitle, 40)}</Subtle>
        {membersOnly ? (
          <Row style={{ gap: t.spacing.xs }}>
            <Lock size={12} color={t.colors.warning} />
            <Text style={{ color: t.colors.warning, fontSize: t.type.caption }}>Members only</Text>
          </Row>
        ) : null}
      </View>
    </Pressable>
  );
}
