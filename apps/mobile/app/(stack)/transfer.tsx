// Takes what another of this person's devices is sending. The QR code that device shows is a link to here,
// `srv://transfer?code=…`, for the phone's own camera. Not every camera app opens those, so this can scan
// one as well.
import { CameraView, useCameraPermissions } from 'expo-camera';
import Constants from 'expo-constants';
import { useLocalSearchParams, useRouter } from 'expo-router';
import { Download, QrCode } from 'lucide-react-native';
import { useEffect, useRef, useState } from 'react';
import { Linking, ScrollView, Switch, Text, View } from 'react-native';

import { useAccounts } from '../../src/accounts/store';
import * as crypto from '../../src/crypto';
import { useHost } from '../../src/host/store';
import { plural, truncate } from '../../src/protocol/format';
import { shortFingerprint } from '../../src/protocol/ownerKey';
import { useTheme } from '../../src/theme/ThemeProvider';
import { receive, type Receiving } from '../../src/transfer/client';
import { isEmpty, parseContents, type Contents } from '../../src/transfer/contents';
import { linkFrom, parseLink, type TransferLink } from '../../src/transfer/link';
import { Body, Button, Card, Field, Heading, Input, Loading, Notice, Row, Subtle, Title } from '../../src/ui/kit';
import { useFollows } from '../../src/watch/follows';

/** Long lists are cut short, as they're only for checking that it's the right one. */
const LISTED = 8;

type Stage =
  | { at: 'start' }
  | { at: 'scanning' }
  /** Opened from a link. Nothing happens until the person says so, as a link can come from anyone. */
  | { at: 'asking'; link: TransferLink }
  | { at: 'receiving' }
  | { at: 'reviewing'; contents: Contents }
  | { at: 'done'; message: string };

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

function fromParams(code: string | undefined, server: string | undefined): { stage: Stage; problem: string | null } {
  if (!code) return { stage: { at: 'start' }, problem: null };
  try { return { stage: { at: 'asking', link: linkFrom(code, server || undefined) }, problem: null }; } catch (e) { return { stage: { at: 'start' }, problem: messageOf(e) }; }
}

export default function Transfer() {
  const { code, server } = useLocalSearchParams<{ code?: string; server?: string }>();
  // Another link opening while this is open starts again with that one.
  return <Page key={`${code ?? ''} ${server ?? ''}`} code={code} server={server} />;
}

function Page({ code, server }: { code?: string; server?: string }) {
  const t = useTheme();
  const router = useRouter();
  const [first] = useState(() => fromParams(code, server));
  const [stage, setStage] = useState<Stage>(first.stage);
  const [problem, setProblem] = useState(first.problem);
  const [typed, setTyped] = useState('');
  const running = useRef<Receiving | null>(null);
  useEffect(() => () => running.current?.cancel(), []);

  const stop = (why: string | null) => {
    running.current?.cancel();
    running.current = null;
    setProblem(why);
    setStage({ at: 'start' });
  };

  const start = async (link: TransferLink) => {
    setProblem(null);
    setStage({ at: 'receiving' });
    const receiving = receive(link, Constants.deviceName ?? 'Phone', crypto);
    running.current = receiving;
    try {
      const contents = parseContents(await receiving.contents, crypto.importKey);
      if (running.current !== receiving) return;
      setStage(isEmpty(contents) ? { at: 'done', message: 'The other device had nothing to send.' } : { at: 'reviewing', contents });
    } catch (e) {
      // If it isn't this one any more, then it was cancelled.
      if (running.current === receiving) stop(messageOf(e));
    }
  };

  const startFrom = (text: string) => {
    try { void start(parseLink(text)); } catch (e) { stop(messageOf(e)); }
  };

  if (stage.at === 'scanning') return <Scanner onScanned={startFrom} onCancel={() => stop(null)} />;
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <Heading>Get from another device</Heading>
      {problem ? <Notice message={problem} /> : null}
      {stage.at === 'start' ? (
        <>
          <Subtle>Brings over the feeds you follow, and your accounts if you choose to. On your computer, open srv's account menu and choose "Other devices".</Subtle>
          <Button kind="primary" icon={QrCode} label="Scan the code" onPress={() => { setProblem(null); setStage({ at: 'scanning' }); }} />
          <Field label="Or paste the code">
            <Row>
              <Input style={{ flex: 1 }} value={typed} onChangeText={setTyped} autoCapitalize="none" autoCorrect={false} placeholder="srv://transfer?code=…" accessibilityLabel="Code" />
              <Button icon={Download} label="Get it" disabled={typed.trim() === ''} onPress={() => startFrom(typed)} />
            </Row>
          </Field>
        </>
      ) : null}
      {stage.at === 'asking' ? (
        <Card style={{ gap: t.spacing.md }}>
          <Title>Set up this phone from your other device?</Title>
          <Body>Only go ahead if you've just scanned a code on a device of your own. You'll see what it sends before anything is saved.</Body>
          <Row>
            <Button kind="primary" label="Continue" onPress={() => void start(stage.link)} />
            <Button label="Cancel" onPress={() => stop(null)} />
          </Row>
        </Card>
      ) : null}
      {stage.at === 'receiving' ? (
        <>
          <Loading message={`Waiting for the other device. Choose Send there, if it asks about "${Constants.deviceName ?? 'Phone'}".`} />
          <Button label="Cancel" onPress={() => stop(null)} />
        </>
      ) : null}
      {stage.at === 'reviewing' ? (
        <Review contents={stage.contents} onSaved={(message) => setStage({ at: 'done', message })} onFailed={setProblem} onCancel={() => stop(null)} />
      ) : null}
      {stage.at === 'done' ? (
        <>
          <Notice kind="ok" message={stage.message} />
          <Button kind="primary" label="Done" onPress={() => router.navigate('/')} />
        </>
      ) : null}
    </ScrollView>
  );
}

function Scanner({ onScanned, onCancel }: { onScanned(text: string): void; onCancel(): void }) {
  const t = useTheme();
  const [permission, request] = useCameraPermissions();
  // The camera sees the same code many times before it's taken away.
  const seen = useRef(false);
  useEffect(() => { if (permission && !permission.granted && permission.canAskAgain) void request(); }, [permission, request]);
  if (!permission) return null;
  if (!permission.granted) {
    return (
      <View style={{ padding: t.spacing.lg, gap: t.spacing.lg }}>
        <Body>To scan the code, srv needs to use the camera. You can also copy the code from your computer, and paste it instead.</Body>
        <Row>
          <Button kind="primary" label="Allow the camera" onPress={() => void (permission.canAskAgain ? request() : Linking.openSettings())} />
          <Button label="Go back" onPress={onCancel} />
        </Row>
      </View>
    );
  }
  return (
    <View style={{ flex: 1 }}>
      <CameraView
        style={{ flex: 1 }}
        facing="back"
        barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
        onBarcodeScanned={({ data }) => { if (!seen.current) { seen.current = true; onScanned(data); } }}
      />
      <View style={{ padding: t.spacing.lg, gap: t.spacing.md }}>
        <Body>Point the camera at the code on your other device.</Body>
        <Button label="Cancel" onPress={onCancel} />
      </View>
    </View>
  );
}

function Part({ label, items, on, onChange }: { label: string; items: string[]; on: boolean; onChange(on: boolean): void }) {
  const t = useTheme();
  const more = items.length - LISTED;
  return (
    <Card style={{ gap: t.spacing.xs }}>
      <Row style={{ justifyContent: 'space-between' }}>
        <Text style={{ color: t.colors.text, fontSize: t.type.body, fontWeight: '600', flex: 1 }}>{label}</Text>
        <Switch value={on} onValueChange={onChange} accessibilityLabel={label} trackColor={{ true: t.colors.primary }} thumbColor={on ? t.colors.onPrimary : t.colors.surface} />
      </Row>
      {items.slice(0, LISTED).map((item, i) => <Subtle key={i} numberOfLines={1}>{truncate(item, 60)}</Subtle>)}
      {more > 0 ? <Subtle>{`and ${more} more`}</Subtle> : null}
    </Card>
  );
}

function Review({ contents, onSaved, onFailed, onCancel }: { contents: Contents; onSaved(message: string): void; onFailed(why: string): void; onCancel(): void }) {
  const [follows, setFollows] = useState(true);
  const [accounts, setAccounts] = useState(true);
  // Someone who's already connected to a host probably wants to keep it.
  const [host, setHost] = useState(() => useHost.getState().url === null);
  const [busy, setBusy] = useState(false);

  const save = async () => {
    setBusy(true);
    try {
      const feeds = follows ? useFollows.getState().add(contents.follows) : 0;
      let added = 0;
      if (accounts) for (const a of contents.accounts) if (await useAccounts.getState().keep(a.privateKeyPem, a.name)) added++;
      const connected = host && contents.host !== null;
      if (connected) useHost.getState().setUrl(contents.host);
      onSaved(`Added ${plural(feeds, 'new feed')} and ${plural(added, 'new account')}.${connected ? ' Hosting is connected to your host.' : ''}`);
    } catch (e) {
      onFailed(messageOf(e));
      setBusy(false);
    }
  };

  const chosen = (follows && contents.follows.length > 0) || (accounts && contents.accounts.length > 0) || (host && contents.host !== null);
  return (
    <>
      <Title>Add these to this phone?</Title>
      {contents.follows.length > 0 ? <Part label={`Feeds you follow (${contents.follows.length})`} items={contents.follows.map((f) => f.title || f.url)} on={follows} onChange={setFollows} /> : null}
      {contents.accounts.length > 0 ? <Part label={`Accounts (${contents.accounts.length})`} items={contents.accounts.map((a) => `${a.name ?? 'Anonymous'} (${shortFingerprint(a.fingerprint)})`)} on={accounts} onChange={setAccounts} /> : null}
      {contents.host ? <Part label="The host you manage" items={[contents.host]} on={host} onChange={setHost} /> : null}
      <Subtle>What's already here stays as it is, except for the host you manage.</Subtle>
      <Row>
        <Button kind="primary" label="Add" busy={busy} disabled={!chosen} onPress={() => void save()} />
        <Button label="Cancel" disabled={busy} onPress={onCancel} />
      </Row>
    </>
  );
}
