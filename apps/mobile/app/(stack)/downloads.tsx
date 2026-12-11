import { useRouter } from 'expo-router';
import { Download as DownloadIcon, Trash2, X } from 'lucide-react-native';
import { Alert, Pressable, ScrollView, Text, View } from 'react-native';

import { formatDate, humanSize, truncate } from '../../src/protocol/format';
import { useTheme } from '../../src/theme/ThemeProvider';
import { Card, EmptyState, Heading, IconButton, ProgressBar, Row, Subtle } from '../../src/ui/kit';
import { useDownloads } from '../../src/watch/downloads';
import { Thumb } from '../../src/watch/Thumb';

export default function Downloads() {
  const t = useTheme();
  const router = useRouter();
  const downloads = useDownloads((s) => s.downloads);
  const activeMap = useDownloads((s) => s.active);
  const cancel = useDownloads((s) => s.cancel);
  const remove = useDownloads((s) => s.remove);
  const active = Object.values(activeMap);
  const total = downloads.reduce((sum, d) => sum + d.size, 0);

  if (downloads.length === 0 && active.length === 0) {
    return <EmptyState icon={DownloadIcon} message="Videos you download show up here" hint="They stay on this device, for watching offline." />;
  }
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.md }}>
      <View>
        <Heading>Downloads</Heading>
        <Subtle>{humanSize(total)} on this device</Subtle>
      </View>
      {active.map((a) => (
        <Card key={a.id} style={{ gap: t.spacing.sm }}>
          <Row>
            <View style={{ flex: 1 }}>
              <Text numberOfLines={1} style={{ color: t.colors.text, fontWeight: '600', fontSize: t.type.body }}>{a.title}</Text>
              <Subtle>{a.total > 0 ? `${humanSize(a.received)} of ${humanSize(a.total)}` : 'Starting…'}</Subtle>
            </View>
            <IconButton icon={X} label={`Cancel ${a.title}`} onPress={() => void cancel(a.id)} />
          </Row>
          <ProgressBar fraction={a.total > 0 ? a.received / a.total : 0} />
        </Card>
      ))}
      {downloads.map((d) => (
        <Pressable key={d.id} onPress={() => router.push({ pathname: '/video', params: { download: d.id } })} accessibilityRole="button" accessibilityLabel={`Play ${d.title}`}>
          <Card>
            <Row style={{ gap: t.spacing.md }}>
              <Thumb url={null} localUri={d.thumbnail} width={128} />
              <View style={{ flex: 1 }}>
                <Text numberOfLines={2} style={{ color: t.colors.text, fontWeight: '600', fontSize: t.type.body }}>{d.title}</Text>
                <Subtle numberOfLines={2}>{truncate(d.feedTitle, 30)} · {humanSize(d.size)} · {formatDate(d.createdAt)}</Subtle>
              </View>
              <IconButton icon={Trash2} label={`Delete ${d.title}`} onPress={() => Alert.alert('Delete this download?', d.title, [
                { text: 'Keep it', style: 'cancel' },
                { text: 'Delete', style: 'destructive', onPress: () => remove(d.id) },
              ])} />
            </Row>
          </Card>
        </Pressable>
      ))}
    </ScrollView>
  );
}
