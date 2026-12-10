// One ApiClient per host and account, so sessions are shared. Asking someone before using plain
// HTTP also lives here, since any signed-in action can be the first to reach a host.
import { Alert } from 'react-native';
import { fetch as expoFetch } from 'expo/fetch';

import { db } from '../db';
import { baseOf, hostBaseOf } from '../protocol/url';
import type { Account } from '../crypto/account';
import { ApiClient, HttpNeedsConfirmation } from './client';
import { ApiError, type Fetch } from './http';

export const appFetch = expoFetch as unknown as Fetch;

const clients = new Map<string, ApiClient>();

export function resetClients(): void { clients.clear(); }

const trustedHosts = (): Set<string> =>
  new Set(db().getAllSync<{ authority: string }>('SELECT authority FROM trusted_http').map((r) => r.authority));

function clientAt(base: string | null, url: string, account: Account): ApiClient {
  if (!base) throw new ApiError(0, `That isn't a web address: ${url}`);
  const key = `${base}|${account.fingerprint}|${account.username ?? ''}`;
  let client = clients.get(key);
  if (!client) {
    client = new ApiClient(base, account, { fetch: appFetch, devBuild: __DEV__, trustedHttpHosts: trustedHosts() });
    clients.set(key, client);
  }
  return client;
}

/** A client for the host serving `url`, a feed or a link from one. */
export const clientFor = (url: string, account: Account): ApiClient => clientAt(hostBaseOf(url), url, account);

/** A client for the host whose base URL is `url`, such as one you're managing. */
export const clientForHost = (url: string, account: Account): ApiClient => clientAt(baseOf(url), url, account);

const asking = new Map<string, Promise<boolean>>();

/** Asks once, however many requests are waiting on the answer. */
function askAboutHttp(authority: string): Promise<boolean> {
  let question = asking.get(authority);
  if (!question) {
    question = showHttpQuestion(authority).finally(() => asking.delete(authority));
    asking.set(authority, question);
  }
  return question;
}

function showHttpQuestion(authority: string): Promise<boolean> {
  return new Promise((resolve) => {
    Alert.alert(
      'Sign in without HTTPS?',
      `${authority} is on your local network but doesn't use HTTPS, so anyone else on this network could read your sign-in and act as you on this host until it expires. Only continue on a network you trust.`,
      [
        { text: 'Cancel', style: 'cancel', onPress: () => resolve(false) },
        { text: 'Continue', style: 'destructive', onPress: () => resolve(true) },
      ],
      { cancelable: true, onDismiss: () => resolve(false) },
    );
  });
}

export class SignInDeclined extends Error {
  constructor() { super('Signing in was cancelled, because this host doesn\'t use HTTPS.'); }
}

/** Runs a signed-in action, asking once per host if it would sign in over plain HTTP. */
export async function withHttpConfirm<T>(action: () => Promise<T> | T): Promise<T> {
  try {
    return await action();
  } catch (e) {
    if (!(e instanceof HttpNeedsConfirmation)) throw e;
    if (!(await askAboutHttp(e.authority))) throw new SignInDeclined();
    db().runSync('INSERT OR IGNORE INTO trusted_http (authority) VALUES (?)', e.authority);
    resetClients();
    return action();
  }
}

export { friendlyError } from './errors';
