// Read-only status. Starting, stopping and the log belong to the machine the host runs on.
import { useQuery } from '@tanstack/react-query';
import { useRouter } from 'expo-router';
import { ScrollView, View } from 'react-native';

import { friendlyError, withHttpConfirm } from '../../../src/api/clients';
import { ApiError } from '../../../src/api/http';
import { useAccounts } from '../../../src/accounts/store';
import { useHostAnswering } from '../../../src/host/hooks';
import { hostClient, useHost } from '../../../src/host/store';
import { plural } from '../../../src/protocol/format';
import { useTheme } from '../../../src/theme/ThemeProvider';
import { Body, Button, Card, Heading, Mono, Notice, Row, Subtle } from '../../../src/ui/kit';

function humanDuration(seconds: number): string {
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

const Detail = ({ label, value }: { label: string; value: string }) => (
  <Row style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}><Subtle>{label}</Subtle><Body selectable>{value}</Body></Row>
);

export default function ServerPage() {
  const t = useTheme();
  const router = useRouter();
  const url = useHost((s) => s.url);
  const account = useAccounts((s) => s.account);
  const answering = useHostAnswering();
  const status = useQuery({
    queryKey: ['host-status', url, account?.fingerprint],
    enabled: !!url && !!account,
    retry: false,
    refetchInterval: 10_000,
    queryFn: () => withHttpConfirm(() => hostClient().serverStatus()),
  });
  const notAdmin = status.error instanceof ApiError && status.error.kind === 'forbidden';
  const color = !url ? t.colors.textMuted : answering.isError ? t.colors.danger : answering.isSuccess ? t.colors.success : t.colors.warning;
  const label = !url ? 'Not connected' : answering.isError ? 'Not reachable' : answering.isSuccess ? 'Running' : 'Checking…';
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }}>
      <Heading>Server</Heading>
      <Row><View style={{ width: 12, height: 12, borderRadius: 6, backgroundColor: color }} /><Body>{label}</Body></Row>
      {!url ? <Button kind="primary" label="Connect to a host" onPress={() => router.push('/host/connection')} /> : (
        <Card style={{ gap: t.spacing.sm }}>
          <Detail label="Address" value={url} />
          {status.data ? <Detail label="Version" value={status.data.version} /> : null}
          {status.data ? <Detail label="Uptime" value={humanDuration(status.data.uptime_secs)} /> : null}
          {status.data ? <Detail label="Public URL" value={status.data.public_url} /> : null}
          {status.data ? <Detail label="Process" value={`pid ${status.data.pid}`} /> : null}
          {status.data ? <Detail label="Content" value={`${plural(status.data.feeds, 'feed')}, ${plural(status.data.videos, 'video')}`} /> : null}
        </Card>
      )}
      {answering.isError ? <Notice message={friendlyError(answering.error)} /> : null}
      {notAdmin && account ? (
        <Card style={{ gap: t.spacing.sm }}>
          <Subtle>You aren't an admin of this host. On the server, run this, then restart it:</Subtle>
          <Mono selectable>srv-host admin add {account.fingerprint}</Mono>
        </Card>
      ) : null}
      {status.error && !notAdmin ? <Notice message={friendlyError(status.error)} /> : null}
      <Subtle>This host runs elsewhere, so it's started and stopped on that machine.</Subtle>
    </ScrollView>
  );
}
