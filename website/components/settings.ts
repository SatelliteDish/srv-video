'use client';
import { useEffect, useState } from 'react';

import { DEFAULT_SETTINGS, EXAMPLE_FEED, type SiteSettings } from '../lib/site.ts';

let loading: Promise<SiteSettings> | null = null;

async function load(): Promise<SiteSettings> {
  try {
    const response = await fetch('/site.json');
    return response.ok ? { ...DEFAULT_SETTINGS, ...((await response.json()) as Partial<SiteSettings>) } : DEFAULT_SETTINGS;
  } catch {
    return DEFAULT_SETTINGS;
  }
}

/** The address of the feed the examples play. Null until it's known, which depends on where this is. */
export function useExampleFeed(): string | null {
  const [settings, setSettings] = useState<SiteSettings | null>(null);
  useEffect(() => { void (loading ??= load()).then(setSettings); }, []);
  return settings && `${settings.videos}/feeds/${EXAMPLE_FEED}.xml`;
}
