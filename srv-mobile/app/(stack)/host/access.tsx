import { useQuery, useQueryClient } from '@tanstack/react-query';
import * as Clipboard from 'expo-clipboard';
import { File as FsFile, Paths } from 'expo-file-system';
import * as Sharing from 'expo-sharing';
import { Copy, FolderOpen, Plus, Trash2, Upload } from 'lucide-react-native';
import { useState } from 'react';
import { ScrollView, Text, View } from 'react-native';

import { friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { HostGate } from '../../../src/host/Gate';
import { useSelectedFeed } from '../../../src/host/hooks';
import { pickTextFile } from '../../../src/host/pick';
import { hostClient } from '../../../src/host/store';
import { exportEntries, formatOfFileName, mergeEntries, normalizeFingerprint, parseEntries } from '../../../src/protocol/access';
import { plural } from '../../../src/protocol/format';
import type { Access, AccessEntry, AccessLists, FeedInfo, ListKind } from '../../../src/protocol/types';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Button, Card, CheckRow, Field, Heading, IconButton, Input, Loading, Mono, Notice, RadioRow, Row, SectionLabel, Subtle } from '../../../src/ui/kit';

const accounts = (n: number) => plural(n, 'account');
const MAX_IMPORT_BYTES = 16 * 1024 * 1024;

function Lists({ feed, lists, onChanged }: { feed: FeedInfo; lists: AccessLists; onChanged(next: AccessLists): void }) {
  const t = useTheme();
  const [fingerprint, setFingerprint] = useState('');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ message: string; ok: boolean } | null>(null);
  const kind: ListKind = lists.access === 'public' ? 'block' : 'allow';
  const other: ListKind = kind === 'block' ? 'allow' : 'block';
  const entries = lists[kind];

  const run = async (action: () => Promise<AccessLists>, done?: string) => {
    setBusy(true);
    setNotice(null);
    try {
      onChanged(await withHttpConfirm(action));
      if (done) setNotice({ message: done, ok: true });
    } catch (e) { setNotice({ message: friendlyError(e), ok: false }); }
    setBusy(false);
  };
  const save = (next: AccessEntry[], done?: string) => run(() => hostClient().setAccessList(feed.slug, kind, next), done);

  const setMode = (access: Access) => void run(() => hostClient().setAccess(feed.slug, access));

  const add = async () => {
    let fp: string;
    try { fp = normalizeFingerprint(fingerprint); } catch (e) { setNotice({ message: (e as Error).message, ok: false }); return; }
    const { merged } = mergeEntries(entries, [{ fingerprint: fp, note: note.trim() }]);
    await save(merged);
    setFingerprint('');
    setNote('');
  };

  const importList = async () => {
    setNotice(null);
    try {
      const picked = await pickTextFile(['text/csv', 'text/comma-separated-values', 'application/json', 'text/plain'], MAX_IMPORT_BYTES, 'That file is too big to be an access list.');
      if (!picked) return;
      const format = formatOfFileName(picked.name);
      if (!format) throw new Error('Choose a .csv or .json file.');
      const incoming = parseEntries(picked.text, format);
      const { merged, added } = mergeEntries(entries, incoming);
      await save(merged, `Imported ${accounts(incoming.length)}: ${added} new.`);
    } catch (e) { setNotice({ message: friendlyError(e), ok: false }); }
  };

  const exportList = async (format: 'csv' | 'json') => {
    const file = new FsFile(Paths.cache, `${feed.slug}-${kind}.${format}`);
    try {
      file.create({ overwrite: true });
      await file.write(exportEntries(entries, format));
      await Sharing.shareAsync(file.uri, { dialogTitle: 'Save this list' });
    } catch (e) { setNotice({ message: friendlyError(e), ok: false }); } finally { if (file.exists) file.delete(); }
  };

  const hint = kind === 'block'
    ? 'Accounts are identified by fingerprint, shown on their account page.'
    : "Accounts are identified by fingerprint, shown on their account page. You and this host's admins always have access.";
  const kept = lists[other].length;
  const membersOnly = lists.access !== 'public';

  return (
    <>
      {notice ? <Notice kind={notice.ok ? 'ok' : 'error'} message={notice.message} /> : null}
      <View style={{ gap: t.spacing.sm }}>
        <SectionLabel>WHO CAN SEE THIS FEED</SectionLabel>
        <Card>
          <RadioRow disabled={busy} label="Public" hint="Anyone can watch. Blocked accounts can't comment or rate, and what they posted is hidden." selected={!membersOnly} onPress={() => setMode('public')} />
          <RadioRow disabled={busy} label="Private" hint="Only allowed accounts can see the feed and its videos." selected={membersOnly} onPress={() => setMode(lists.access === 'teaser' ? 'teaser' : 'private')} />
          {membersOnly ? (
            <View style={{ marginLeft: t.spacing.xl }}>
              <CheckRow disabled={busy} checked={lists.access === 'teaser'} label="Teaser: show titles, descriptions and thumbnails to everyone; only allowed accounts can watch" onPress={() => setMode(lists.access === 'teaser' ? 'private' : 'teaser')} />
            </View>
          ) : null}
        </Card>
      </View>

      <View style={{ gap: t.spacing.sm }}>
        <SectionLabel>{kind === 'block' ? 'BLOCKED ACCOUNTS' : 'ALLOWED ACCOUNTS'}</SectionLabel>
        <Subtle>{hint}</Subtle>
        <Field label="Account fingerprint">
          <Input value={fingerprint} onChangeText={setFingerprint} placeholder="64 hex characters" accessibilityLabel="Account fingerprint" autoCapitalize="none" autoCorrect={false} style={{ fontFamily: 'monospace' }} />
        </Field>
        <Field label="Note (optional)">
          <Input value={note} onChangeText={setNote} maxLength={200} placeholder="Patreon: jane" accessibilityLabel="Note" />
        </Field>
        <Button kind="primary" icon={Plus} label="Add" disabled={busy || fingerprint.trim() === ''} onPress={() => void add()} />
        <Row style={{ flexWrap: 'wrap' }}>
          <Subtle style={{ flexGrow: 1 }}>{accounts(entries.length)}</Subtle>
          <Button icon={FolderOpen} label="Import" disabled={busy} onPress={() => void importList()} />
          <Button icon={Upload} label="CSV" disabled={entries.length === 0} onPress={() => void exportList('csv')} />
          <Button icon={Upload} label="JSON" disabled={entries.length === 0} onPress={() => void exportList('json')} />
        </Row>
        {entries.map((e) => (
          <Card key={e.fingerprint}>
            <Mono selectable numberOfLines={1}>{e.fingerprint}</Mono>
            <Row>
              <Text style={{ color: t.colors.text, fontSize: t.type.small, flex: 1 }}>{e.note}</Text>
              <IconButton icon={Copy} size={18} label="Copy fingerprint" onPress={() => void Clipboard.setStringAsync(e.fingerprint)} />
              <IconButton icon={Trash2} size={18} label={`Remove ${e.note || e.fingerprint}`} disabled={busy} onPress={() => void save(entries.filter((x) => x.fingerprint !== e.fingerprint))} />
            </Row>
          </Card>
        ))}
        {kept > 0 ? <Subtle>{accounts(kept)} {other === 'allow' ? 'allowed' : 'blocked'} are kept, but not used while the feed is {lists.access}.</Subtle> : null}
      </View>
    </>
  );
}

function AccessPage() {
  const t = useTheme();
  const { selected } = useSelectedFeed();
  const queryClient = useQueryClient();
  const key = ['host-access', selected?.slug];
  const lists = useQuery({ queryKey: key, enabled: !!selected, retry: false, queryFn: () => withHttpConfirm(() => hostClient().accessLists(selected!.slug)) });
  if (!selected) return null;
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <View>
        <Heading numberOfLines={1}>{selected.title}</Heading>
        <Subtle>Access</Subtle>
      </View>
      {lists.isLoading ? <Loading message="Loading…" /> : null}
      {lists.error ? <Notice message={friendlyError(lists.error)} /> : null}
      {lists.data ? <Lists feed={selected} lists={lists.data} onChanged={(next) => { queryClient.setQueryData(key, next); void queryClient.invalidateQueries({ queryKey: ['host-feeds'] }); }} /> : null}
    </ScrollView>
  );
}

export default function Access_() {
  return <HostGate><AccessPage /></HostGate>;
}
