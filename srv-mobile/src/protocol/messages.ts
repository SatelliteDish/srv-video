// The exact strings an account signs. Must match srv-core/src/api/{auth,social}.rs byte for byte.
import type { Vote } from './types';

export const authMessage = (audience: string, nonce: string): string =>
  `srv-auth-v1\n${audience}\n${nonce}`;

export const commentMessage = (
  audience: string, video: string, parent: string | null, createdAt: number, name: string, body: string,
): string => `srv-comment-v1\n${audience}\n${video}\n${parent ?? ''}\n${createdAt}\n${name}\n${body}`;

export type Rated = { video: string } | { comment: string };

export function ratingMessage(audience: string, target: Rated, ratedAtMs: number, vote: Vote | null): string {
  const [kind, id] = 'video' in target ? ['srv-rating-v1', target.video] : ['srv-comment-rating-v1', target.comment];
  return `${kind}\n${audience}\n${id}\n${ratedAtMs}\n${vote ?? 'none'}`;
}

/** Hosts count Unicode characters, not UTF-16 units. */
export const charCount = (s: string): number => [...s].length;

export const MAX_COMMENT_CHARS = 2000;
export const MAX_NAME_CHARS = 64;
/** Shown, and signed, for accounts without a username. */
export const ANONYMOUS = 'Anonymous';

/** The name to sign with: trimmed, or Anonymous. */
export const signingName = (username: string | null | undefined): string => username?.trim() || ANONYMOUS;

/** A comment body as it should be signed: no `\r`, trimmed. */
export const cleanCommentBody = (body: string): string => body.replace(/\r/g, '').trim();

/** Why a comment can't be posted, or null if it can. Hosts allow only `\n` and `\t` as control characters. */
export function commentProblem(body: string): string | null {
  if (body === '') return 'Write something first.';
  if (charCount(body) > MAX_COMMENT_CHARS) return `Comments can be at most ${MAX_COMMENT_CHARS} characters.`;
  if (/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/.test(body)) return 'That comment has characters hosts don\'t accept.';
  return null;
}

/** Why a username can't be used, or null if it can. */
export function nameProblem(name: string): string | null {
  const n = name.trim();
  if (n === '' || charCount(n) > MAX_NAME_CHARS) return `Names are 1 to ${MAX_NAME_CHARS} characters.`;
  if (/[\u0000-\u001f\u007f-\u009f]/.test(n)) return 'Names can\'t contain control characters.';
  return null;
}
