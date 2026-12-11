import * as Clipboard from 'expo-clipboard';
import { File as FsFile, Paths } from 'expo-file-system';
import * as Sharing from 'expo-sharing';
import { Copy, Download, Plus, QrCode, Trash2, Upload } from 'lucide-react-native';
import { useRouter } from 'expo-router';
import { useState } from 'react';
import { Alert, ScrollView, Text, View } from 'react-native';

import { useAccounts, type Profile } from '../../src/accounts/store';
import { pickTextFile } from '../../src/host/pick';
import { usingJsCrypto } from '../../src/crypto';
import { shortFingerprint } from '../../src/protocol/ownerKey';
import { useTheme } from '../../src/theme/ThemeProvider';
import { Button, Card, Field, Heading, Input, Mono, Notice, RadioRow, Row, SectionLabel, Subtle } from '../../src/ui/kit';

function Details({ profile, onNotice }: { profile: Profile; onNotice(message: string, ok: boolean): void }) {
  const t = useTheme();
  const { rename, remove, exportPem } = useAccounts.getState();
  const [name, setName] = useState(profile.username ?? '');
  const copy = async (what: string, value: string) => { await Clipboard.setStringAsync(value); onNotice(`${what} copied`, true); };

  const exportKey = () => Alert.alert(
    'Export your private key?',
    "Anyone with this file can act as this account, for good. Only keep it somewhere you trust. It's how you move this account to another device.",
    [
      { text: 'Cancel', style: 'cancel' },
      {
        text: 'Export', style: 'destructive', onPress: () => void (async () => {
          const file = new FsFile(Paths.cache, `srv-account-${profile.fingerprint.slice(0, 8)}.pem`);
          try {
            file.create({ overwrite: true });
            await file.write(await exportPem(profile.fingerprint));
            await Sharing.shareAsync(file.uri, { mimeType: 'application/x-pem-file', dialogTitle: 'Save your account key' });
          } catch (e) {
            onNotice(e instanceof Error ? e.message : String(e), false);
          } finally {
            // The key shouldn't linger in the cache once it's been handed over.
            if (file.exists) file.delete();
          }
        })(),
      },
    ],
  );

  const removeKey = () => Alert.alert(
    'Remove this account from this device?',
    "Its key will be deleted from this device. Without an exported copy, you'll lose this identity for good, including ownership of its feeds and comments.",
    [
      { text: 'Keep it', style: 'cancel' },
      { text: 'Remove', style: 'destructive', onPress: () => void remove(profile.fingerprint).catch((e: Error) => onNotice(e.message, false)) },
    ],
  );

  return (
    <View style={{ gap: t.spacing.md }}>
      <Field label="Name" hint="Hosts learn your new name the next time you comment there.">
        <Row>
          <Input style={{ flex: 1 }} value={name} onChangeText={setName} maxLength={64} placeholder="Anonymous" accessibilityLabel="Name" />
          <Button label="Save" disabled={name.trim() === (profile.username ?? '')} onPress={() => void rename(profile.fingerprint, name).then(() => onNotice('Name saved', true)).catch((e: Error) => onNotice(e.message, false))} />
        </Row>
      </Field>
      <Field label="Fingerprint" hint="Give this to a feed's owner to be added to its list.">
        <Mono selectable>{profile.fingerprint}</Mono>
      </Field>
      <Row style={{ flexWrap: 'wrap' }}>
        <Button icon={Copy} label="Copy fingerprint" onPress={() => void copy('Fingerprint', profile.fingerprint)} />
        <Button icon={Copy} label="Copy public key" onPress={() => void copy('Public key', profile.publicKeyPem)} />
        <Button icon={Upload} label="Export private key" onPress={exportKey} />
        <Button kind="danger" icon={Trash2} label="Remove" onPress={removeKey} />
      </Row>
    </View>
  );
}

export default function Accounts() {
  const t = useTheme();
  const router = useRouter();
  const profiles = useAccounts((s) => s.profiles);
  const active = useAccounts((s) => s.active);
  const { activate, create, importPem } = useAccounts.getState();
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ message: string; ok: boolean } | null>(null);
  const report = (message: string, ok: boolean) => setNotice({ message, ok });
  const failed = (e: unknown) => report(e instanceof Error ? e.message : String(e), false);

  const makeNew = async () => {
    setBusy(true);
    try { await create(name); setName(''); report('Account created. Export its key if you ever want to move it.', true); } catch (e) { failed(e); }
    setBusy(false);
  };
  const importKey = async () => {
    try {
      // Keys are small: anything big isn't one.
      const picked = await pickTextFile(['*/*'], 64 * 1024, 'That file is too big to be an account key.');
      if (!picked) return;
      await importPem(picked.text);
      report('Account imported.', true);
    } catch (e) { failed(e); }
  };

  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <Heading>Accounts</Heading>
      <Subtle>An account is a key kept on this device. There's no sign-up and no password, and you don't need one to watch public feeds.</Subtle>
      {notice ? <Notice kind={notice.ok ? 'ok' : 'error'} message={notice.message} /> : null}
      <Card>
        <RadioRow label="No account" hint="Watch anonymously" selected={!active} onPress={() => void activate(null)} />
        {profiles.map((p) => (
          <RadioRow key={p.fingerprint} label={p.username ?? 'Anonymous'} hint={shortFingerprint(p.fingerprint)} selected={active?.fingerprint === p.fingerprint} onPress={() => void activate(p.fingerprint).catch(failed)} />
        ))}
      </Card>
      {active ? (
        <View style={{ gap: t.spacing.sm }}>
          <SectionLabel>THIS ACCOUNT</SectionLabel>
          <Card><Details key={active.fingerprint} profile={active} onNotice={report} /></Card>
        </View>
      ) : null}
      <View style={{ gap: t.spacing.sm }}>
        <SectionLabel>ADD AN ACCOUNT</SectionLabel>
        <Card style={{ gap: t.spacing.md }}>
          <Field label="Name (optional)">
            <Input value={name} onChangeText={setName} maxLength={64} placeholder="Anonymous" accessibilityLabel="New account name" />
          </Field>
          <Row style={{ flexWrap: 'wrap' }}>
            <Button kind="primary" icon={Plus} label="New account" busy={busy} onPress={() => void makeNew()} />
            <Button icon={Download} label="Import a .pem file" onPress={() => void importKey()} />
            <Button icon={QrCode} label="Get from another device" onPress={() => router.navigate('/transfer')} />
          </Row>
          {usingJsCrypto ? <Text style={{ color: t.colors.textMuted, fontSize: t.type.caption }}>Creating an account can take a few minutes in Expo Go. You can keep using the app meanwhile, or import a key instead.</Text> : null}
          <Text style={{ color: t.colors.textMuted, fontSize: t.type.caption }}>Use srv on a computer? Get your accounts and the feeds you follow from there.</Text>
        </Card>
      </View>
    </ScrollView>
  );
}
