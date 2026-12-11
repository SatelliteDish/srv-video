import { useQuery, useQueryClient } from '@tanstack/react-query';
import * as Clipboard from 'expo-clipboard';
import { useRouter } from 'expo-router';
import { Film, Image as ImageIcon, Link, Pencil, Trash2, Upload } from 'lucide-react-native';
import { useState } from 'react';
import { Alert, FlatList, Text, View } from 'react-native';

import { friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { HostGate } from '../../../src/host/Gate';
import { useSelectedFeed } from '../../../src/host/hooks';
import { LinkList } from '../../../src/host/LinkList';
import { pickImage } from '../../../src/host/pick';
import { hostClient } from '../../../src/host/store';
import { readImage } from '../../../src/host/upload';
import { formatVideoRef } from '../../../src/protocol/links';
import { formatDate, humanSize, parseTags, plural } from '../../../src/protocol/format';
import type { FeedInfo, VideoInfo } from '../../../src/protocol/types';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Button, Card, EmptyState, Field, Heading, IconButton, Input, Loading, Notice, Row, Subtle } from '../../../src/ui/kit';

type Note = { message: string; ok: boolean } | null;

function EditForm({ video, onDone, onNote }: { video: VideoInfo; onDone(saved: boolean): void; onNote(n: Note): void }) {
  const t = useTheme();
  const [title, setTitle] = useState(video.meta.title);
  const [description, setDescription] = useState(video.meta.description ?? '');
  const [tags, setTags] = useState(video.meta.tags.join(', '));
  const [related, setRelated] = useState(video.meta.related);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      // The route replaces everything, so what this form doesn't show is sent back unchanged.
      await withHttpConfirm(() => hostClient().updateVideo(video.id, {
        ...video.meta, title: title.trim(), description: description.trim() === '' ? null : description.trim(), tags: parseTags(tags), related,
      }));
      onNote({ message: 'Saved', ok: true });
      onDone(true);
    } catch (e) { onNote({ message: friendlyError(e), ok: false }); }
    setBusy(false);
  };
  const changeThumbnail = async () => {
    try {
      const picked = await pickImage();
      if (!picked) return;
      setBusy(true);
      const bytes = await readImage(picked, 'thumbnail');
      await withHttpConfirm(() => hostClient().setVideoThumbnail(video.id, bytes));
      onNote({ message: 'Thumbnail changed', ok: true });
      onDone(true);
    } catch (e) { onNote({ message: friendlyError(e), ok: false }); }
    setBusy(false);
  };
  return (
    <Card style={{ gap: t.spacing.md }}>
      <Field label="Title"><Input value={title} onChangeText={setTitle} accessibilityLabel="Title" /></Field>
      <Field label="Description"><Input value={description} onChangeText={setDescription} multiline accessibilityLabel="Description" /></Field>
      <Field label="Tags (comma-separated)"><Input value={tags} onChangeText={setTags} accessibilityLabel="Tags" autoCapitalize="none" /></Field>
      <Field label="Related videos"><LinkList kind="videos" links={related} onChange={setRelated} /></Field>
      <Button icon={ImageIcon} label={video.has_thumbnail ? 'Change thumbnail' : 'Add a thumbnail'} disabled={busy} onPress={() => void changeThumbnail()} />
      <Row>
        <Button kind="primary" label="Save" busy={busy} disabled={title.trim() === ''} onPress={() => void save()} />
        <Button label="Cancel" onPress={() => onDone(false)} />
      </Row>
    </Card>
  );
}

function VideoRow({ video, feed, onEdit, onChanged, onNote }: { video: VideoInfo; feed: FeedInfo; onEdit(): void; onChanged(): void; onNote(n: Note): void }) {
  const t = useTheme();
  const info = [humanSize(video.size), formatDate(video.created_at), plural(video.views, 'view')];
  const converting = video.status === 'pending' || video.status === 'processing';
  const remove = () => Alert.alert('Delete this video for good?', video.meta.title, [
    { text: 'Keep it', style: 'cancel' },
    {
      text: 'Delete', style: 'destructive', onPress: () => void withHttpConfirm(() => hostClient().deleteVideo(video.id))
        .then(onChanged).catch((e) => onNote({ message: friendlyError(e), ok: false })),
    },
  ]);
  const copy = async () => {
    await Clipboard.setStringAsync(formatVideoRef({ feedUrl: hostClient().feedUrl(feed.slug), guid: video.id }));
    onNote({ message: 'srv link copied', ok: true });
  };
  return (
    <Card style={{ gap: t.spacing.xs }}>
      <Row style={{ alignItems: 'flex-start' }}>
        {video.has_thumbnail ? <ImageIcon size={22} color={t.colors.textMuted} /> : <Film size={22} color={t.colors.textMuted} />}
        <View style={{ flex: 1 }}>
          <Text style={{ color: t.colors.text, fontSize: t.type.body, fontWeight: '600' }}>{video.meta.title}</Text>
          {converting ? <Text style={{ color: t.colors.warning, fontSize: t.type.small }}>Converting, not visible yet</Text> : null}
          {video.status === 'failed' ? <Text style={{ color: t.colors.danger, fontSize: t.type.small }}>Conversion failed: {video.status_error ?? 'unknown error'}</Text> : null}
          <Subtle>{info.join('  ·  ')}</Subtle>
          {video.meta.tags.length ? <Subtle>{video.meta.tags.map((tag) => `#${tag}`).join(' ')}</Subtle> : null}
        </View>
      </Row>
      <Row style={{ justifyContent: 'flex-end' }}>
        <IconButton icon={Link} size={20} label="Copy srv link" onPress={() => void copy()} />
        <IconButton icon={Pencil} size={20} label={`Edit ${video.meta.title}`} onPress={onEdit} />
        <IconButton icon={Trash2} size={20} label={`Delete ${video.meta.title}`} onPress={remove} />
      </Row>
    </Card>
  );
}

function VideoList() {
  const t = useTheme();
  const router = useRouter();
  const { selected } = useSelectedFeed();
  const queryClient = useQueryClient();
  const [editing, setEditing] = useState<string | null>(null);
  const [note, setNote] = useState<Note>(null);
  const key = ['host-videos', selected?.slug];
  const videos = useQuery({
    queryKey: key,
    enabled: !!selected,
    retry: false,
    queryFn: () => withHttpConfirm(() => hostClient().listVideos(selected!.slug)),
    // The host reports status only here, so keep checking while something's converting.
    refetchInterval: (q) => (q.state.data?.some((v) => v.status === 'pending' || v.status === 'processing') ? 5000 : false),
  });
  const reload = () => void queryClient.invalidateQueries({ queryKey: key });
  if (!selected) return null;
  return (
    <FlatList
      data={videos.data ?? []}
      keyExtractor={(v) => v.id}
      keyboardShouldPersistTaps="handled"
      contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.sm, flexGrow: 1 }}
      refreshing={videos.isRefetching}
      onRefresh={reload}
      ListHeaderComponent={(
        <View style={{ gap: t.spacing.sm, marginBottom: t.spacing.xs }}>
          <Row><Heading style={{ flex: 1 }} numberOfLines={1}>{selected.title}</Heading><Button kind="primary" icon={Upload} label="New video" onPress={() => router.push('/host/new')} /></Row>
          {note ? <Notice kind={note.ok ? 'ok' : 'error'} message={note.message} /> : null}
          {videos.error ? <Notice message={friendlyError(videos.error)} /> : null}
        </View>
      )}
      ListEmptyComponent={videos.isLoading ? <Loading message="Loading…" /> : <EmptyState icon={Film} message="No videos in this feed yet" action={<Button label="Post a video" onPress={() => router.push('/host/new')} />} />}
      renderItem={({ item }) => (editing === item.id
        ? <EditForm video={item} onNote={setNote} onDone={(saved) => { setEditing(null); if (saved) reload(); }} />
        : <VideoRow video={item} feed={selected} onEdit={() => setEditing(item.id)} onChanged={reload} onNote={setNote} />)}
    />
  );
}

export default function Videos() {
  return <HostGate><VideoList /></HostGate>;
}
