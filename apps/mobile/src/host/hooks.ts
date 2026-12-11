// Server data for Host mode. Everything here talks to the one connected host.
import { useQuery } from '@tanstack/react-query';

import { appFetch, friendlyError, withHttpConfirm } from '../api/clients';
import { checkIsHost } from '../api/http';
import { useAccounts } from '../accounts/store';
import { hostClient, useHost } from './store';

/** Whether the host is answering. Needs no account. */
export const useHostAnswering = (enabled = true) => {
  const url = useHost((s) => s.url);
  return useQuery({
    queryKey: ['host-answering', url],
    enabled: enabled && !!url,
    refetchInterval: 5000,
    retry: false,
    queryFn: async () => checkIsHost(await appFetch(`${url}/api/v1/health`)),
  });
};

export const useHostFeeds = () => {
  const url = useHost((s) => s.url);
  const fingerprint = useAccounts((s) => s.active?.fingerprint ?? null);
  return useQuery({
    queryKey: ['host-feeds', url, fingerprint],
    enabled: !!url && !!fingerprint,
    retry: false,
    queryFn: () => withHttpConfirm(() => hostClient().listFeeds()),
  });
};

/** The feed being posted to: the chosen one if it still exists, otherwise the first. */
export function useSelectedFeed() {
  const feeds = useHostFeeds();
  const slug = useHost((s) => s.selectedSlug);
  const list = feeds.data ?? [];
  return { feeds, list, selected: list.find((f) => f.slug === slug) ?? list[0] ?? null };
}

export type HostGate = 'ok' | 'no-account' | 'no-host' | 'unreachable' | 'no-feeds' | 'loading' | 'error';

/** Pages need these in order: an account, a reachable host, then a feed. */
export function useHostGate(needsFeed: boolean): { gate: HostGate; message: string | null } {
  const account = useAccounts((s) => s.account);
  const url = useHost((s) => s.url);
  const answering = useHostAnswering();
  const { feeds, list } = useSelectedFeed();
  if (!account) return { gate: 'no-account', message: null };
  if (!url) return { gate: 'no-host', message: null };
  if (answering.isError) return { gate: 'unreachable', message: friendlyError(answering.error) };
  if (!needsFeed) return { gate: 'ok', message: null };
  if (feeds.isError) return { gate: 'error', message: friendlyError(feeds.error) };
  if (feeds.isLoading) return { gate: 'loading', message: null };
  return list.length === 0 ? { gate: 'no-feeds', message: null } : { gate: 'ok', message: null };
}
