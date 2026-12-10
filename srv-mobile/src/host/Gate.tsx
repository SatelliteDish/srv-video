// What a Host page shows until it can work: an account, then a host, then a feed. In that order,
// like the desktop.
import { useQueryClient } from '@tanstack/react-query';
import { useRouter } from 'expo-router';
import { Link2, Rss, Server, UserRound } from 'lucide-react-native';
import type { ReactNode } from 'react';

import { Button, EmptyState, Loading } from '../ui/kit';
import { useHostGate } from './hooks';

export function HostGate({ needsFeed = true, children }: { needsFeed?: boolean; children: ReactNode }) {
  const router = useRouter();
  const queryClient = useQueryClient();
  const { gate, message } = useHostGate(needsFeed);
  switch (gate) {
    case 'ok': return <>{children}</>;
    case 'loading': return <Loading message="Loading…" />;
    case 'no-account':
      return <EmptyState icon={UserRound} message="Hosting needs an account" hint="Create or import one first." action={<Button kind="primary" label="Choose an account" onPress={() => router.push('/accounts')} />} />;
    case 'no-host':
      return <EmptyState icon={Link2} message="Connect to a host" hint="This app manages hosts running elsewhere. Your device never serves videos itself." action={<Button kind="primary" label="Connect" onPress={() => router.push('/host/connection')} />} />;
    case 'unreachable':
      return <EmptyState icon={Server} message="Can't reach the host" hint={message ?? undefined} action={<Button label="Connection" onPress={() => router.push('/host/connection')} />} />;
    case 'no-feeds':
      return <EmptyState icon={Rss} message="Create your first feed to post to" action={<Button kind="primary" label="New feed" onPress={() => router.push({ pathname: '/host/feed', params: { create: '1' } })} />} />;
    case 'error':
      return <EmptyState icon={Server} message="Could not load feeds" hint={message ?? undefined} action={<Button label="Try again" onPress={() => void queryClient.invalidateQueries({ queryKey: ['host-feeds'] })} />} />;
  }
}
