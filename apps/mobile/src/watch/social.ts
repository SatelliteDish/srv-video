// Comments, ratings and views for one video. Reading needs no account. Signed-in reads add your
// own votes, but only if they wouldn't first need the plain-HTTP question: reading isn't worth
// interrupting someone for.
import { useCallback, useEffect, useRef, useState } from 'react';

import { HttpNeedsConfirmation, type ApiClient } from '../api/client';
import { appFetch, clientFor, friendlyError, withHttpConfirm } from '../api/clients';
import { checked, parseJson } from '../api/http';
import type { Account } from '../crypto/account';
import { sha256Hex } from '../crypto';
import { useAccounts } from '../accounts/store';
import type { Feed, VideoPost } from '../protocol/feed';
import { spkiDer } from '../protocol/ownerKey';
import type { Comment, RatingSummary, Views, Vote } from '../protocol/types';
import { isWebUrl } from '../protocol/url';

const getJson = async <T,>(url: string, method: 'GET' | 'POST' = 'GET'): Promise<T> => {
  if (!isWebUrl(url)) throw new Error(`Not a web address: ${url}`);
  return parseJson<T>(await checked(await appFetch(url, { method })));
};

const quietClient = (url: string, account: Account | null): ApiClient | null => {
  if (!account) return null;
  try { return clientFor(url, account); } catch (e) { if (e instanceof HttpNeedsConfirmation) return null; throw e; }
};

export function ownerFingerprint(feed: Feed): string | null {
  if (!feed.owner) return null;
  try { return sha256Hex(spkiDer(feed.owner.modulus, feed.owner.exponent)); } catch { return null; }
}

/** Replies come straight after their parent from the host; keep that shape when adding. */
function insertComment(list: Comment[], added: Comment): Comment[] {
  if (!added.parent) return [added, ...list];
  let at = list.findIndex((c) => c.id === added.parent);
  if (at === -1) return [...list, added];
  at++;
  while (at < list.length && list[at].parent === added.parent) at++;
  return [...list.slice(0, at), added, ...list.slice(at)];
}

export function useSocial(post: VideoPost) {
  const account = useAccounts((s) => s.account);
  const fingerprint = account?.fingerprint ?? null;
  const [comments, setComments] = useState<Comment[] | null>(null);
  const [rating, setRating] = useState<RatingSummary | null>(null);
  const [views, setViews] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const counted = useRef<string | null>(null);

  const { commentUrl, ratingUrl, viewsUrl, guid } = post;
  const fail = useCallback((e: unknown) => setError(friendlyError(e)), []);

  const refresh = useCallback(async () => {
    if (commentUrl) {
      const client = quietClient(commentUrl, account);
      const list = client ? client.myComments(commentUrl) : getJson<Comment[]>(commentUrl);
      await list.then(setComments).catch(() => setComments((c) => c ?? []));
    }
    if (ratingUrl) {
      const client = quietClient(ratingUrl, account);
      const summary = client ? client.myRating(ratingUrl) : getJson<RatingSummary>(ratingUrl);
      await summary.then(setRating).catch(() => undefined);
    }
  }, [account, commentUrl, ratingUrl]);

  useEffect(() => { void refresh(); }, [refresh]);

  // Counted when the page opens, once, ignoring failures.
  useEffect(() => {
    if (!viewsUrl || counted.current === viewsUrl) return;
    counted.current = viewsUrl;
    void getJson<Views>(viewsUrl, 'POST').then((v) => setViews(v.views)).catch(() =>
      getJson<Views>(viewsUrl).then((v) => setViews(v.views)).catch(() => undefined));
  }, [viewsUrl]);

  const vote = useCallback(async (next: Vote) => {
    if (!ratingUrl || !guid || !account) return;
    const before = rating;
    const clearing = before?.mine === next;
    const target: Vote | null = clearing ? null : next;
    // Shown straight away, and rolled back if the host refuses.
    setRating(applyVote(before, target));
    try {
      setRating(await withHttpConfirm(() => clientFor(ratingUrl, account).rate(ratingUrl, guid, target)));
      setError(null);
    } catch (e) { setRating(before); fail(e); }
  }, [account, fail, guid, rating, ratingUrl]);

  const voteComment = useCallback(async (comment: Comment, next: Vote) => {
    if (!commentUrl || !account) return;
    const target: Vote | null = comment.rating.mine === next ? null : next;
    const replace = (rating: RatingSummary) => setComments((list) => list?.map((c) => (c.id === comment.id ? { ...c, rating } : c)) ?? null);
    replace(applyVote(comment.rating, target));
    try {
      replace(await withHttpConfirm(() => clientFor(commentUrl, account).rateComment(comment.id, target)));
      setError(null);
    } catch (e) { replace(comment.rating); fail(e); }
  }, [account, commentUrl, fail]);

  const post_ = useCallback(async (body: string, parent: string | null): Promise<boolean> => {
    if (!commentUrl || !guid || !account) return false;
    try {
      const added = await withHttpConfirm(() => clientFor(commentUrl, account).postComment(commentUrl, guid, parent, body));
      setComments((list) => insertComment(list ?? [], added));
      setError(null);
      return true;
    } catch (e) { fail(e); return false; }
  }, [account, commentUrl, fail, guid]);

  const remove = useCallback(async (comment: Comment) => {
    if (!commentUrl || !account) return;
    try {
      await withHttpConfirm(() => clientFor(commentUrl, account).deleteComment(comment.id));
      setComments((list) => list?.filter((c) => c.id !== comment.id && c.parent !== comment.id) ?? null);
      setError(null);
    } catch (e) { fail(e); }
  }, [account, commentUrl, fail]);

  return { comments, rating, views, error, fingerprint, vote, voteComment, post: post_, remove };
}

export function applyVote(before: RatingSummary | null, next: Vote | null): RatingSummary {
  const s = { likes: before?.likes ?? 0, dislikes: before?.dislikes ?? 0, mine: before?.mine ?? null };
  if (s.mine === 'like') s.likes--;
  if (s.mine === 'dislike') s.dislikes--;
  if (next === 'like') s.likes++;
  if (next === 'dislike') s.dislikes++;
  return { ...s, mine: next };
}
