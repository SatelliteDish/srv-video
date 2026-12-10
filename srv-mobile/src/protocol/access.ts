// Importing and exporting a feed's block/allow lists. Port of srv-core/src/host/access.rs.
import type { AccessEntry } from './types';

export type ListFormat = 'csv' | 'json';

export class AccessListError extends Error {}

export function normalizeFingerprint(raw: string): string {
  const fingerprint = raw.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(fingerprint)) {
    throw new AccessListError(`"${raw.trim()}" isn't an account fingerprint (64 hex characters, shown on the account page)`);
  }
  return fingerprint;
}

function clean(entry: AccessEntry): AccessEntry {
  const note = entry.note.trim();
  if (/[\u0000-\u001f\u007f-\u009f]/.test(note) || [...note].length > 200) {
    throw new AccessListError('notes must be one line of at most 200 characters');
  }
  return { fingerprint: normalizeFingerprint(entry.fingerprint), note };
}

/** `existing` plus `incoming`, without duplicates. A non-empty incoming note replaces the old one. */
export function mergeEntries(existing: AccessEntry[], incoming: AccessEntry[]): { merged: AccessEntry[]; added: number } {
  const merged = existing.map((e) => ({ ...e }));
  let added = 0;
  for (const entry of incoming) {
    const found = merged.find((e) => e.fingerprint === entry.fingerprint);
    if (!found) { merged.push({ ...entry }); added++; }
    else if (entry.note !== '') found.note = entry.note;
  }
  return { merged, added };
}

/** RFC 4180 records: quoted fields may hold commas, doubled quotes and newlines. */
function csvRecords(input: string): string[][] {
  const records: string[][] = [];
  let record: string[] = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < input.length; i++) {
    const c = input[i];
    if (quoted) {
      if (c === '"' && input[i + 1] === '"') { field += '"'; i++; }
      else if (c === '"') quoted = false;
      else field += c;
    } else if (c === '"' && field.trim() === '') { field = ''; quoted = true; }
    else if (c === ',') { record.push(field); field = ''; }
    else if (c === '\n' || c === '\r') {
      if (c === '\r' && input[i + 1] === '\n') i++;
      record.push(field); field = ''; records.push(record); record = [];
    } else field += c;
  }
  if (quoted) throw new AccessListError(`line ${records.length + 1}: a quoted field never ends`);
  if (field !== '' || record.length) { record.push(field); records.push(record); }
  return records;
}

function parseCsv(input: string): AccessEntry[] {
  const entries: AccessEntry[] = [];
  csvRecords(input).forEach((record, i) => {
    const line = i + 1;
    const first = (record[0] ?? '').trim();
    if (first === '' || (line === 1 && first.toLowerCase() === 'fingerprint')) return;
    try {
      entries.push(clean({ fingerprint: first, note: (record[1] ?? '').trim() }));
    } catch (e) {
      throw new AccessListError(`line ${line}: ${(e as Error).message}`);
    }
  });
  return entries;
}

function parseJson(input: string): AccessEntry[] {
  const shape = 'expected a JSON array of fingerprints or {"fingerprint", "note"} objects';
  let items: unknown;
  try { items = JSON.parse(input); } catch (e) { throw new AccessListError(`${shape} (${(e as Error).message})`); }
  if (!Array.isArray(items)) throw new AccessListError(shape);
  return items.map((item, i) => {
    const raw = item as { fingerprint?: unknown; note?: unknown } | string;
    const entry = typeof raw === 'string' ? { fingerprint: raw, note: '' } : { fingerprint: raw?.fingerprint, note: raw?.note ?? '' };
    if (typeof entry.fingerprint !== 'string' || typeof entry.note !== 'string') throw new AccessListError(shape);
    try {
      return clean(entry as AccessEntry);
    } catch (e) {
      throw new AccessListError(`entry ${i + 1}: ${(e as Error).message}`);
    }
  });
}

export function parseEntries(input: string, format: ListFormat): AccessEntry[] {
  return mergeEntries([], format === 'csv' ? parseCsv(input) : parseJson(input)).merged;
}

const csvField = (s: string) => (/[",\r\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);

export function exportEntries(entries: AccessEntry[], format: ListFormat): string {
  if (format === 'json') return JSON.stringify(entries, null, 2);
  return ['fingerprint,note', ...entries.map((e) => `${csvField(e.fingerprint)},${csvField(e.note)}`)].join('\n') + '\n';
}

export const formatOfFileName = (name: string): ListFormat | null =>
  name.toLowerCase().endsWith('.csv') ? 'csv' : name.toLowerCase().endsWith('.json') ? 'json' : null;
