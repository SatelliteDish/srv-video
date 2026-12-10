import { useQueryClient } from '@tanstack/react-query';
import { useRouter } from 'expo-router';
import { Film, FolderOpen, Image as ImageIcon, Plus, Upload, X } from 'lucide-react-native';
import { useState } from 'react';
import { ScrollView, Text, View } from 'react-native';

import { friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { HostGate } from '../../../src/host/Gate';
import { useSelectedFeed } from '../../../src/host/hooks';
import { LinkList } from '../../../src/host/LinkList';
import { isVideoName, pickImage, pickVideoFromFiles, pickVideoFromGallery, titleFromName } from '../../../src/host/pick';
import { hostClient } from '../../../src/host/store';
import { readImage, useUpload, type PickedFile } from '../../../src/host/upload';
import { humanSize, parseTags } from '../../../src/protocol/format';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Button, Card, Field, Heading, IconButton, Input, Notice, ProgressBar, Row, Subtle } from '../../../src/ui/kit';

function Progress() {
  const t = useTheme();
  const router = useRouter();
  const job = useUpload((s) => s.job)!;
  const cancel = useUpload((s) => s.cancel);
  const fraction = job.total > 0 ? job.sent / job.total : 0;
  const status = job.sent >= job.total && job.total > 0
    ? 'Finishing up…'
    : `${humanSize(job.sent)} of ${humanSize(job.total)} (${Math.floor(fraction * 100)}%)`;
  return (
    <View style={{ padding: t.spacing.lg, gap: t.spacing.lg }}>
      <Heading>Uploading</Heading>
      <Text style={{ color: t.colors.text, fontSize: t.type.body }}>"{job.title}" to {job.feedTitle}</Text>
      <ProgressBar fraction={fraction} />
      <Subtle>{status}</Subtle>
      <Row style={{ flexWrap: 'wrap' }}>
        <Button kind="danger" label="Cancel upload" onPress={cancel} />
        <Button label="Keep browsing" onPress={() => router.navigate('/host/videos')} />
      </Row>
      <Notice kind="warning" message="Keep the app open until this finishes. If you leave it or lose your connection, the upload can stop, and it would have to start over." />
    </View>
  );
}

interface Reference { title: string; url: string }

function Form() {
  const t = useTheme();
  const router = useRouter();
  const queryClient = useQueryClient();
  const { selected } = useSelectedFeed();
  const outcome = useUpload((s) => s.outcome);
  const clearOutcome = useUpload((s) => s.clearOutcome);
  const [file, setFile] = useState<PickedFile | null>(null);
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [tags, setTags] = useState('');
  const [thumbnail, setThumbnail] = useState<PickedFile | null>(null);
  const [references, setReferences] = useState<Reference[]>([]);
  const [related, setRelated] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);


  const choose = async (pick: () => Promise<PickedFile | null>) => {
    setProblem(null);
    clearOutcome();
    try {
      const picked = await pick();
      if (!picked) return;
      if (!isVideoName(picked.name)) { setProblem('Choose an MP4, MOV, WebM or MKV file.'); return; }
      setFile(picked);
      if (title.trim() === '') setTitle(titleFromName(picked.name));
    } catch (e) { setProblem(friendlyError(e)); }
  };
  const chooseThumbnail = async () => {
    setProblem(null);
    try {
      const picked = await pickImage();
      if (!picked) return;
      await readImage(picked, 'thumbnail'); // Checked now, not hours into the upload.
      setThumbnail(picked);
    } catch (e) { setProblem(friendlyError(e)); }
  };
  const publish = async () => {
    if (!file || !selected) return;
    setProblem(null);
    const grouped: Record<string, string[]> = {};
    for (const r of references) if (r.title.trim() && r.url.trim()) (grouped[r.title.trim()] ??= []).push(r.url.trim());
    const description_ = description.trim();
    try {
      const client = await withHttpConfirm(() => hostClient());
      const info = await useUpload.getState().start({
        client, slug: selected.slug, feedTitle: selected.title, video: file, thumbnail,
        meta: { title: title.trim(), thumbnail: null, description: description_ === '' ? null : description_, tags: parseTags(tags), references: grouped, related },
      });
      if (info) {
        void queryClient.invalidateQueries({ queryKey: ['host-videos', selected.slug] });
        setFile(null); setTitle(''); setDescription(''); setTags(''); setThumbnail(null); setReferences([]); setRelated([]);
      }
    } catch (e) { setProblem(friendlyError(e)); }
  };
  const setRef = (i: number, change: Partial<Reference>) => setReferences((list) => list.map((r, j) => (i === j ? { ...r, ...change } : r)));

  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <Heading>New video</Heading>
      <Notice kind="ok" message={`Posting to ${selected?.title ?? '—'} (change it in the menu)`} />
      {outcome?.ok ? <Notice kind="ok" message={`Published "${outcome.title}". It stays hidden until the host finishes converting it.`} action={<Button kind="text" label="View" onPress={() => { clearOutcome(); router.navigate('/host/videos'); }} />} /> : null}
      {outcome?.ok && outcome.warning ? <Notice kind="warning" message={outcome.warning} /> : null}
      {outcome && !outcome.ok ? <Notice message={outcome.message} /> : null}
      {outcome && !outcome.ok && outcome.canCarryOn ? (
        <Button
          label="Carry on uploading"
          onPress={() => void useUpload.getState().carryOn().then((info) => {
            if (info && selected) void queryClient.invalidateQueries({ queryKey: ['host-videos', selected.slug] });
          })}
        />
      ) : null}
      {problem ? <Notice message={problem} /> : null}

      <Card style={{ gap: t.spacing.md }}>
        {file ? (
          <Row>
            <Film size={22} color={t.colors.textMuted} />
            <View style={{ flex: 1 }}>
              <Text numberOfLines={1} style={{ color: t.colors.text, fontSize: t.type.body }}>{file.name}</Text>
              <Subtle>{humanSize(file.size)}</Subtle>
            </View>
          </Row>
        ) : null}
        <Row style={{ flexWrap: 'wrap' }}>
          <Button kind={file ? 'secondary' : 'primary'} icon={Film} label={file ? 'Change' : 'Choose from gallery'} onPress={() => void choose(pickVideoFromGallery)} />
          <Button icon={FolderOpen} label="Choose from files" onPress={() => void choose(pickVideoFromFiles)} />
        </Row>
        <Subtle>MP4, MOV, WebM or MKV. Large files are streamed, not loaded into memory.</Subtle>
      </Card>

      <Field label="Title"><Input value={title} onChangeText={setTitle} placeholder="What's it called?" accessibilityLabel="Title" /></Field>
      <Field label="Description"><Input value={description} onChangeText={setDescription} multiline placeholder="Tell viewers about it" accessibilityLabel="Description" /></Field>
      <Field label="Tags (comma-separated)"><Input value={tags} onChangeText={setTags} placeholder="cats, tutorial" accessibilityLabel="Tags" autoCapitalize="none" /></Field>

      <Field label="Thumbnail (optional)" hint="PNG, JPEG or WebP, up to 5 MiB.">
        {thumbnail ? (
          <Row>
            <ImageIcon size={20} color={t.colors.textMuted} />
            <Text numberOfLines={1} style={{ color: t.colors.text, flex: 1 }}>{thumbnail.name}</Text>
            <IconButton icon={X} label="Remove thumbnail" onPress={() => setThumbnail(null)} />
          </Row>
        ) : <Button icon={ImageIcon} label="Choose an image" onPress={() => void chooseThumbnail()} />}
      </Field>

      <Field label="References (optional)" hint="Links to things mentioned in the video, like sources or sponsors.">
        <View style={{ gap: t.spacing.sm }}>
          {references.map((r, i) => (
            <Row key={i}>
              <View style={{ flex: 1, gap: t.spacing.xs }}>
                <Input value={r.title} onChangeText={(title_) => setRef(i, { title: title_ })} placeholder="Sources" accessibilityLabel="Reference group" />
                <Input value={r.url} onChangeText={(url) => setRef(i, { url })} placeholder="https://…" accessibilityLabel="Reference link" autoCapitalize="none" keyboardType="url" />
              </View>
              <IconButton icon={X} label="Remove reference" onPress={() => setReferences((list) => list.filter((_, j) => j !== i))} />
            </Row>
          ))}
          <Button icon={Plus} label="Add a reference" onPress={() => setReferences((list) => [...list, { title: '', url: '' }])} />
        </View>
      </Field>

      <Field label="Related videos (optional)" hint={'srv videos you recommend with this one ("Copy srv link" on any video). They\'re suggested first.'}>
        <LinkList kind="videos" links={related} onChange={setRelated} />
      </Field>

      <Button kind="primary" icon={Upload} label="Publish" disabled={!file || title.trim() === '' || !selected} onPress={() => void publish()} />
      <Subtle>You'll need to keep the app open while it uploads. {file ? 'It can\'t resume if interrupted.' : ''}</Subtle>
    </ScrollView>
  );
}

export default function NewVideo() {
  const job = useUpload((s) => s.job);
  // The form stays mounted underneath, so a failed or cancelled upload keeps what was typed.
  return (
    <HostGate>
      {job ? <Progress /> : null}
      <View style={job ? { display: 'none' } : { flex: 1 }}><Form /></View>
    </HostGate>
  );
}
