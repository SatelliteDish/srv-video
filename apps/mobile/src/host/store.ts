// The one remote host this device manages, like the desktop's "A remote host". Watching never
// needs one: this is only for Host mode. There's deliberately no default, as "this device"
// isn't a place videos can be hosted.
import { create } from 'zustand';

import { clientForHost } from '../api/clients';
import type { ApiClient } from '../api/client';
import { useAccounts } from '../accounts/store';
import { getSetting, setSetting } from '../db/settings';

const CONNECTION = 'host_url';
const SELECTED = 'host_feed';

interface HostState {
  url: string | null;
  selectedSlug: string | null;
  load(): void;
  setUrl(url: string | null): void;
  select(slug: string | null): void;
}

export const useHost = create<HostState>((set) => ({
  url: null,
  selectedSlug: null,
  load() { set({ url: getSetting(CONNECTION), selectedSlug: getSetting(SELECTED) }); },
  setUrl(url) { setSetting(CONNECTION, url); setSetting(SELECTED, null); set({ url, selectedSlug: null }); },
  select(slug) { setSetting(SELECTED, slug); set({ selectedSlug: slug }); },
}));

/** A client for the connected host as the active account. Throws if there's no host or account. */
export function hostClient(): ApiClient {
  const url = useHost.getState().url;
  const account = useAccounts.getState().account;
  if (!url) throw new Error('No host connected');
  if (!account) throw new Error('No account');
  return clientForHost(url, account);
}
