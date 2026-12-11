// What's different about your copy. It's in config.local.json, which isn't committed, as it has an email
// address in it and this repository is public.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

export interface Config {
  /**
   * A domain that's managed in Route 53, in the same AWS account. The site goes here, and the rest goes on
   * `videos.` and `transfer.` in front of it. Without one, everything gets an address from AWS.
   */
  domain?: string;
  /** Who can publish the example videos. `srv-host account` shows yours. */
  admins: string[];
  /** Emails you when the account's AWS bill gets to 80% of this in a month. It doesn't stop anything. */
  budget: { email: string; monthlyUsd: number };
}

export function loadConfig(folder = import.meta.dirname): Config {
  const file = join(folder, 'config.local.json');
  if (!existsSync(file)) throw new Error('Copy infra/config.example.json to infra/config.local.json, and put your details in it');
  const { domain, admins, budget } = JSON.parse(readFileSync(file, 'utf8')) as Partial<Config>;
  if (!Array.isArray(admins)) throw new Error(`${file} needs "admins", a list of fingerprints`);
  if (!budget?.email?.includes('@') || !(budget.monthlyUsd > 0)) {
    throw new Error(`${file} needs "budget", with your email and a monthly limit, for a warning if this ever costs more than it should`);
  }
  return { domain: domain || undefined, admins, budget };
}
