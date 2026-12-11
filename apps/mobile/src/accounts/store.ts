// Accounts on this device. The private key lives in the Keychain or Keystore and never in the
// database. A key's fingerprint identifies it everywhere.
import * as SecureStore from 'expo-secure-store';
import { create } from 'zustand';

import type { Account } from '../crypto/account';
import { generateKey, importKey, signPss, type KeyPair } from '../crypto';
import { db } from '../db';
import { getSetting, setSetting } from '../db/settings';
import { nameProblem } from '../protocol/messages';
import { resetClients } from '../api/clients';

export interface Profile { fingerprint: string; publicKeyPem: string; username: string | null }

const ACTIVE = 'active_account';
const keyName = (fingerprint: string) => `account.${fingerprint}`;
// Kept out of device backups and transfers: moving an account is an explicit export.
const KEY_OPTIONS: SecureStore.SecureStoreOptions = { keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY };

interface Row { fingerprint: string; public_key: string; username: string | null }

function loadProfiles(): Profile[] {
  return db()
    .getAllSync<Row>('SELECT fingerprint, public_key, username FROM accounts ORDER BY created_at')
    .map((r) => ({ fingerprint: r.fingerprint, publicKeyPem: r.public_key, username: r.username }));
}

interface AccountsState {
  profiles: Profile[];
  active: Profile | null;
  /** Unlocked signing account for `active`. */
  account: Account | null;
  load(): Promise<void>;
  activate(fingerprint: string | null): Promise<void>;
  create(username: string): Promise<Profile>;
  importPem(pem: string): Promise<Profile>;
  /** Adds an account from another device, without switching to it unless there's none. Returns whether it's new. */
  keep(pem: string, username: string | null): Promise<boolean>;
  rename(fingerprint: string, username: string): Promise<void>;
  remove(fingerprint: string): Promise<void>;
  exportPem(fingerprint: string): Promise<string>;
}

async function unlock(profile: Profile): Promise<Account> {
  const pem = await SecureStore.getItemAsync(keyName(profile.fingerprint), KEY_OPTIONS);
  if (!pem) throw new Error("This account's key isn't on this device any more.");
  return {
    publicKeyPem: profile.publicKeyPem,
    fingerprint: profile.fingerprint,
    username: profile.username,
    sign: (message) => signPss(pem, message),
  };
}

async function add(pair: KeyPair, username: string | null): Promise<Profile> {
  await SecureStore.setItemAsync(keyName(pair.fingerprint), pair.privateKeyPem, KEY_OPTIONS);
  db().runSync(
    `INSERT INTO accounts (fingerprint, public_key, username, created_at) VALUES (?, ?, ?, ?)
     ON CONFLICT (fingerprint) DO UPDATE SET username = COALESCE(excluded.username, username)`,
    pair.fingerprint, pair.publicKeyPem, username, Date.now(),
  );
  return { fingerprint: pair.fingerprint, publicKeyPem: pair.publicKeyPem, username };
}

export const useAccounts = create<AccountsState>((set, get) => ({
  profiles: [],
  active: null,
  account: null,

  async load() {
    const profiles = loadProfiles();
    set({ profiles });
    const saved = getSetting(ACTIVE);
    const active = profiles.find((p) => p.fingerprint === saved) ?? null;
    if (active) await get().activate(active.fingerprint);
  },

  async activate(fingerprint) {
    const profile = get().profiles.find((p) => p.fingerprint === fingerprint) ?? null;
    const account = profile ? await unlock(profile) : null;
    setSetting(ACTIVE, profile?.fingerprint ?? null);
    resetClients();
    set({ active: profile, account });
  },

  async create(username) {
    const name = username.trim();
    if (name !== '') { const problem = nameProblem(name); if (problem) throw new Error(problem); }
    const profile = await add(await generateKey(), name === '' ? null : name);
    set({ profiles: loadProfiles() });
    await get().activate(profile.fingerprint);
    return profile;
  },

  async importPem(pem) {
    const profile = await add(importKey(pem), null);
    set({ profiles: loadProfiles() });
    await get().activate(profile.fingerprint);
    return profile;
  },

  async keep(pem, username) {
    const pair = importKey(pem);
    const isNew = !get().profiles.some((p) => p.fingerprint === pair.fingerprint);
    // One that's already here keeps its name.
    if (isNew) {
      await add(pair, username);
      set({ profiles: loadProfiles() });
    }
    if (!get().active) await get().activate(pair.fingerprint);
    return isNew;
  },

  async rename(fingerprint, username) {
    const name = username.trim();
    if (name !== '') { const problem = nameProblem(name); if (problem) throw new Error(problem); }
    db().runSync('UPDATE accounts SET username = ? WHERE fingerprint = ?', name === '' ? null : name, fingerprint);
    set({ profiles: loadProfiles() });
    if (get().active?.fingerprint === fingerprint) await get().activate(fingerprint);
  },

  async remove(fingerprint) {
    await SecureStore.deleteItemAsync(keyName(fingerprint), KEY_OPTIONS);
    db().runSync('DELETE FROM accounts WHERE fingerprint = ?', fingerprint);
    set({ profiles: loadProfiles() });
    if (get().active?.fingerprint === fingerprint) await get().activate(null);
  },

  async exportPem(fingerprint) {
    const pem = await SecureStore.getItemAsync(keyName(fingerprint), KEY_OPTIONS);
    if (!pem) throw new Error("This account's key isn't on this device any more.");
    return pem;
  },
}));
