import { db } from './index';

export const getSetting = (key: string): string | null =>
  db().getFirstSync<{ value: string }>('SELECT value FROM settings WHERE key = ?', key)?.value ?? null;

export function setSetting(key: string, value: string | null): void {
  if (value === null) db().runSync('DELETE FROM settings WHERE key = ?', key);
  else db().runSync('INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value', key, value);
}
