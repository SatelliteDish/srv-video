// Pictures feeds link to. They're untrusted, so downloads are capped, and only http(s) URLs are
// fetched. Saved under a hash of the URL: names never come from a feed, and a private thumbnail's
// URL holds a token. A failure just means showing the placeholder; it isn't retried this session.
import { Directory, File, Paths } from 'expo-file-system';
import { useEffect, useState } from 'react';

import { appFetch } from '../api/clients';
import { fetchLimited, MAX_IMAGE_BYTES } from '../api/http';
import { sha256Hex } from '../crypto';
import { isWebUrl } from '../protocol/url';

const resolved = new Map<string, string | null>();
const pending = new Map<string, Promise<string | null>>();

async function download(url: string): Promise<string | null> {
  try {
    const dir = new Directory(Paths.cache, 'images');
    if (!dir.exists) dir.create({ intermediates: true });
    const file = new File(dir, sha256Hex(url));
    if (!file.exists) {
      const { response, bytes } = await fetchLimited(appFetch, url, MAX_IMAGE_BYTES);
      if (!response.ok || bytes.length === 0) return null;
      file.create({ overwrite: true });
      await file.write(bytes);
    }
    return file.uri;
  } catch {
    return null;
  }
}

export function loadImage(url: string): Promise<string | null> {
  if (resolved.has(url)) return Promise.resolve(resolved.get(url)!);
  let job = pending.get(url);
  if (!job) {
    job = download(url).then((uri) => { resolved.set(url, uri); pending.delete(url); return uri; });
    pending.set(url, job);
  }
  return job;
}

/** A local copy of a feed's picture, or null while loading or if there isn't one. */
export function useRemoteImage(url: string | null | undefined): string | null {
  const usable = url && isWebUrl(url) ? url : null;
  const [loaded, setLoaded] = useState<{ url: string; uri: string | null } | null>(null);
  useEffect(() => {
    if (!usable || resolved.has(usable)) return;
    let live = true;
    void loadImage(usable).then((uri) => { if (live) setLoaded({ url: usable, uri }); });
    return () => { live = false; };
  }, [usable]);
  if (!usable) return null;
  return resolved.get(usable) ?? (loaded?.url === usable ? loaded.uri : null);
}
