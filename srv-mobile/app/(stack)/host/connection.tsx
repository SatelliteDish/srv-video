// The desktop's Settings page, for a remote host only: a phone never runs a server.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Alert, ScrollView } from 'react-native';

import { appFetch, clientFor, friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { checked, parseJson } from '../../../src/api/http';
import { useAccounts } from '../../../src/accounts/store';
import { useHost } from '../../../src/host/store';
import type { Health } from '../../../src/protocol/types';
import { originOf, withScheme } from '../../../src/protocol/url';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Button, Field, Heading, Input, Notice, Row, Subtle } from '../../../src/ui/kit';

export default function Connection() {
  const t = useTheme();
  const saved = useHost((s) => s.url);
  const setUrl = useHost((s) => s.setUrl);
  const account = useAccounts((s) => s.account);
  const queryClient = useQueryClient();
  const [input, setInput] = useState(saved ?? '');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ message: string; ok: boolean } | null>(null);

  const finish = (url: string, message: string, ok: boolean) => {
    setUrl(url);
    setInput(url);
    void queryClient.invalidateQueries();
    setNotice({ message, ok });
  };

  const save = async () => {
    const entered = withScheme(input);
    const origin = originOf(entered);
    if (!origin) { setNotice({ message: "That isn't a web address.", ok: false }); return; }
    setBusy(true);
    setNotice(null);
    try {
      // Refusing a public http:// address shouldn't depend on it answering.
      if (account) await withHttpConfirm(() => clientFor(origin, account));
      const health = parseJson<Health>(await checked(await appFetch(`${origin}/api/v1/health`)));
      // Signing in now finds an address mismatch or an HTTP refusal here, not on some later page.
      if (account) await withHttpConfirm(() => clientFor(origin, account).currentSession());
      finish(origin, `Connected to srv ${health.version}.`, true);
    } catch (e) {
      const message = friendlyError(e);
      Alert.alert("Couldn't connect", `${message}\n\nSave this address anyway?`, [
        { text: 'Go back', style: 'cancel', onPress: () => setNotice({ message, ok: false }) },
        { text: 'Save anyway', onPress: () => finish(origin, message, false) },
      ]);
    }
    setBusy(false);
  };

  const disconnect = () => { setUrl(null); setInput(''); setNotice(null); void queryClient.invalidateQueries(); };

  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }} keyboardShouldPersistTaps="handled">
      <Heading>Connection</Heading>
      <Subtle>The host you upload to and manage. It's started, stopped and configured on the machine it runs on. You don't need this just to watch: open any feed's link in Watching.</Subtle>
      <Field label="Host address" hint="Use the address in the host's public_url setting, at the root of its domain. It needs https:// unless it's on your local network.">
        <Input value={input} onChangeText={(v) => { setInput(v); setNotice(null); }} onSubmitEditing={() => void save()} placeholder="https://videos.example.com"
          accessibilityLabel="Host address" autoCapitalize="none" autoCorrect={false} keyboardType="url" />
      </Field>
      {notice ? <Notice kind={notice.ok ? 'ok' : 'error'} message={notice.message} /> : null}
      <Row>
        <Button kind="primary" label="Save" busy={busy} disabled={input.trim() === ''} onPress={() => void save()} />
        {saved ? <Button label="Disconnect" onPress={disconnect} /> : null}
      </Row>
    </ScrollView>
  );
}
