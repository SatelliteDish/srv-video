import { useQueryClient } from '@tanstack/react-query';
import * as Clipboard from 'expo-clipboard';
import { useLocalSearchParams, useRouter } from 'expo-router';
import { Copy, Image as ImageIcon, Trash2 } from 'lucide-react-native';
import { useEffect, useRef, useState } from 'react';
import { Alert, ScrollView, View } from 'react-native';

import { friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { ApiError } from '../../../src/api/http';
import { HostGate } from '../../../src/host/Gate';
import { useSelectedFeed } from '../../../src/host/hooks';
import { LinkList } from '../../../src/host/LinkList';
import { pickImage } from '../../../src/host/pick';
import { hostClient, useHost } from '../../../src/host/store';
import { readImage } from '../../../src/host/upload';
import { SLUG_RULE, suggestSlug } from '../../../src/protocol/format';
import { isWebUrl } from '../../../src/protocol/url';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Button, Field, Heading, Input, Mono, Notice, Row, Subtle } from '../../../src/ui/kit';

function FeedForm({ creating }: { creating: boolean }) {
  const t = useTheme();
  const router = useRouter();
  const queryClient = useQueryClient();
  const select = useHost((s) => s.select);
  const { selected } = useSelectedFeed();
  const feed = creating ? null : selected;
  const [title, setTitle] = useState('');
  const [slug, setSlug] = useState('');
  const [slugEdited, setSlugEdited] = useState(false);
  const [description, setDescription] = useState('');
  const [link, setLink] = useState('');
  const [image, setImage] = useState('');
  const [related, setRelated] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ message: string; ok: boolean } | null>(null);

  // Creating a feed turns this page into that feed's editor, and the confirmation should survive.
  const keepNotice = useRef(false);
  useEffect(() => {
    /* eslint-disable react-hooks/set-state-in-effect -- Loads the form when the selected feed changes. */
    if (keepNotice.current) keepNotice.current = false; else setNotice(null);
    setTitle(feed?.title ?? ''); setSlug(feed?.slug ?? ''); setSlugEdited(false); setDescription(feed?.description ?? '');
    setLink(feed?.link ?? ''); setImage(feed?.image ?? ''); setRelated(feed?.related ?? []);
    /* eslint-enable react-hooks/set-state-in-effect */
  }, [feed?.slug, creating]); // eslint-disable-line react-hooks/exhaustive-deps

  const reload = () => queryClient.invalidateQueries({ queryKey: ['host-feeds'] });
  const fail = (e: unknown) => {
    // Creating a feed is for a host's admins, which is set on the host itself.
    const message = e instanceof ApiError && e.kind === 'forbidden' && creating
      ? "Only this host's admins can create feeds. See the Server page for how to become one."
      : friendlyError(e);
    setNotice({ message, ok: false });
  };
  const slugProblem = creating && slug !== '' && !SLUG_RULE.test(slug) ? 'Lowercase letters, digits and dashes, not starting or ending with a dash.' : null;
  const imageProblem = image.trim() !== '' && !isWebUrl(image.trim()) ? 'That has to be a web address.' : null;

  const submit = async () => {
    setBusy(true);
    setNotice(null);
    const fields = { title: title.trim(), link: link.trim(), description: description.trim(), image: image.trim() === '' ? null : image.trim(), related };
    try {
      if (creating) {
        const made = await withHttpConfirm(() => hostClient().createFeed(slug, fields));
        select(made.slug);
        await reload();
        keepNotice.current = true;
        router.setParams({ create: undefined });
        setNotice({ message: `Created ${made.title}.`, ok: true });
      } else if (feed) {
        await withHttpConfirm(() => hostClient().updateFeed(feed.slug, fields));
        await reload();
        setNotice({ message: 'Saved', ok: true });
      }
    } catch (e) { fail(e); }
    setBusy(false);
  };

  const uploadImage = async () => {
    if (!feed) return;
    try {
      const picked = await pickImage();
      if (!picked) return;
      setBusy(true);
      const bytes = await readImage(picked, 'feed image');
      await withHttpConfirm(() => hostClient().setFeedImage(feed.slug, bytes));
      await reload();
      setNotice({ message: 'Image uploaded', ok: true });
    } catch (e) { fail(e); }
    setBusy(false);
  };
  const removeImage = async () => {
    if (!feed) return;
    try {
      setBusy(true);
      await withHttpConfirm(() => hostClient().removeFeedImage(feed.slug));
      await reload();
    } catch (e) { fail(e); }
    setBusy(false);
  };

  const remove = () => feed && Alert.alert(`Delete "${feed.title}"?`, 'This deletes the feed and all of its videos, and can\'t be undone.', [
    { text: 'Keep it', style: 'cancel' },
    {
      text: 'Delete', style: 'destructive', onPress: () => void withHttpConfirm(() => hostClient().deleteFeed(feed.slug))
        .then(() => { select(null); return reload(); }).catch(fail),
    },
  ]);

  const url = feed ? hostClient().feedUrl(feed.slug) : null;
  const canSubmit = !busy && title.trim() !== '' && slug.trim() !== '' && !slugProblem && !imageProblem;
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <Heading>{creating ? 'New feed' : 'Feed'}</Heading>
      {url ? (
        <Field label="Viewers follow">
          <Row><Mono selectable numberOfLines={2} style={{ flex: 1 }}>{url}</Mono><Button icon={Copy} label="Copy" onPress={() => void Clipboard.setStringAsync(url).then(() => setNotice({ message: 'Link copied', ok: true }))} /></Row>
        </Field>
      ) : null}
      <Field label="Title">
        <Input value={title} placeholder="My videos" accessibilityLabel="Title" onChangeText={(v) => { setTitle(v); if (creating && !slugEdited) setSlug(suggestSlug(v)); }} />
      </Field>
      {creating ? (
        <Field label="Slug (in the feed's URL; can't be changed later)" hint={slugProblem ?? 'Lowercase letters, digits and dashes.'}>
          <Input value={slug} placeholder="my-videos" accessibilityLabel="Slug" autoCapitalize="none" autoCorrect={false} onChangeText={(v) => { setSlug(v); setSlugEdited(true); }} />
        </Field>
      ) : null}
      <Field label="Description"><Input value={description} onChangeText={setDescription} multiline placeholder="What's this feed about?" accessibilityLabel="Description" /></Field>
      <Field label="Website (optional)"><Input value={link} onChangeText={setLink} placeholder="https://…" accessibilityLabel="Website" autoCapitalize="none" keyboardType="url" /></Field>
      <Field label="Image (optional)" hint={imageProblem ?? 'A web address, or upload one. An uploaded image takes priority.'}>
        <View style={{ gap: t.spacing.sm }}>
          <Input value={image} onChangeText={setImage} placeholder="https://…" accessibilityLabel="Image address" autoCapitalize="none" keyboardType="url" />
          {feed ? (
            <Row style={{ flexWrap: 'wrap' }}>
              <Button icon={ImageIcon} label={feed.has_image_file ? 'Replace uploaded image' : 'Upload an image'} disabled={busy} onPress={() => void uploadImage()} />
              {feed.has_image_file ? <Button label="Remove upload" disabled={busy} onPress={() => void removeImage()} /> : null}
            </Row>
          ) : <Subtle>You can upload an image once the feed exists.</Subtle>}
        </View>
      </Field>
      <Field label="Related feeds (optional)" hint="Other srv feeds you recommend. Viewers' suggestions follow these links.">
        <LinkList kind="feeds" links={related} onChange={setRelated} />
      </Field>
      {notice ? <Notice kind={notice.ok ? 'ok' : 'error'} message={notice.message} /> : null}
      <Row style={{ flexWrap: 'wrap' }}>
        <Button kind="primary" label={creating ? 'Create feed' : 'Save'} busy={busy} disabled={!canSubmit} onPress={() => void submit()} />
        {!creating && feed ? <Button kind="danger" icon={Trash2} label="Delete feed" disabled={busy} onPress={remove} /> : null}
      </Row>
    </ScrollView>
  );
}

export default function FeedPage() {
  const { create } = useLocalSearchParams<{ create?: string }>();
  const creating = create === '1';
  // Creating doesn't need a feed to exist yet, which is the point.
  return <HostGate needsFeed={!creating}><FeedForm creating={creating} /></HostGate>;
}
