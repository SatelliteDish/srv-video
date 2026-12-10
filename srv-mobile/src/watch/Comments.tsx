import { useRouter } from 'expo-router';
import { Reply, ThumbsDown, ThumbsUp, Trash2 } from 'lucide-react-native';
import { useState } from 'react';
import { Alert, Pressable, Text, View } from 'react-native';

import { charCount, cleanCommentBody, commentProblem, MAX_COMMENT_CHARS } from '../protocol/messages';
import { formatDate, plural } from '../protocol/format';
import { shortFingerprint } from '../protocol/ownerKey';
import type { Comment, RatingSummary, Vote } from '../protocol/types';
import { useTheme } from '../theme/ThemeProvider';
import { Button, Input, Loading, Mono, Notice, Row, Subtle, Title } from '../ui/kit';
import type { useSocial } from './social';

export function useNeedAccount() {
  const router = useRouter();
  return () => Alert.alert('Choose an account', 'Voting and commenting need an account. Watching doesn\'t.', [
    { text: 'Not now', style: 'cancel' },
    { text: 'Choose an account', onPress: () => router.push('/accounts') },
  ]);
}

export function Votes({ rating, onVote, size = 18 }: { rating: RatingSummary | null; onVote(v: Vote): void; size?: number }) {
  const t = useTheme();
  const button = (vote: Vote, Icon: typeof ThumbsUp, count: number, label: string) => {
    const mine = rating?.mine === vote;
    const color = mine ? t.colors.primary : t.colors.textMuted;
    return (
      <Pressable onPress={() => onVote(vote)} accessibilityRole="button" accessibilityLabel={`${label}, ${count}`} accessibilityState={{ selected: mine }}
        style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.xs, minHeight: 44, minWidth: 44, justifyContent: 'center' }}>
        <Icon size={size} color={color} />
        <Text style={{ color, fontSize: t.type.small }}>{count}</Text>
      </Pressable>
    );
  };
  return <Row>{button('like', ThumbsUp, rating?.likes ?? 0, 'Like')}{button('dislike', ThumbsDown, rating?.dislikes ?? 0, 'Dislike')}</Row>;
}

function CommentBox({ onSend, placeholder, onCancel, autoFocus }: { onSend(body: string): Promise<boolean>; placeholder: string; onCancel?(): void; autoFocus?: boolean }) {
  const t = useTheme();
  const [body, setBody] = useState('');
  const [busy, setBusy] = useState(false);
  const clean = cleanCommentBody(body);
  const problem = clean === '' ? null : commentProblem(clean);
  const count = charCount(clean);
  const send = async () => {
    setBusy(true);
    if (await onSend(clean)) { setBody(''); onCancel?.(); }
    setBusy(false);
  };
  return (
    <View style={{ gap: t.spacing.xs }}>
      <Input value={body} onChangeText={setBody} multiline placeholder={placeholder} accessibilityLabel={placeholder} autoFocus={autoFocus} style={{ minHeight: 64 }} />
      {problem ? <Subtle style={{ color: t.colors.danger }}>{problem}</Subtle> : null}
      {count > MAX_COMMENT_CHARS * 0.9 ? <Subtle>{count} / {MAX_COMMENT_CHARS}</Subtle> : null}
      <Row style={{ justifyContent: 'flex-end' }}>
        {onCancel ? <Button kind="text" label="Cancel" onPress={onCancel} /> : null}
        <Button kind="primary" label="Post" busy={busy} disabled={clean === '' || !!problem} onPress={() => void send()} />
      </Row>
    </View>
  );
}

export function Comments({ social, canModerate }: { social: ReturnType<typeof useSocial>; canModerate: boolean }) {
  const t = useTheme();
  const needAccount = useNeedAccount();
  const [replyingTo, setReplyingTo] = useState<string | null>(null);
  const { comments, fingerprint } = social;
  if (comments === null) return <Loading />;

  const remove = (c: Comment) => Alert.alert('Delete this comment?', c.parent ? undefined : 'Replies to it go too.', [
    { text: 'Keep it', style: 'cancel' },
    { text: 'Delete', style: 'destructive', onPress: () => void social.remove(c) },
  ]);

  // The reply box goes at the end of the thread being replied to.
  const lastInThread = (c: Comment, i: number) => {
    const thread = c.parent ?? c.id;
    const next = comments[i + 1];
    return !next || (next.parent ?? next.id) !== thread;
  };

  return (
    <View style={{ gap: t.spacing.md }}>
      <Title>{plural(comments.length, 'comment')}</Title>
      {social.error ? <Notice message={social.error} /> : null}
      {fingerprint
        ? <CommentBox placeholder="Add a comment" onSend={(b) => social.post(b, null)} />
        : <Button label="Choose an account to comment" onPress={needAccount} />}
      {comments.map((c, i) => (
        <View key={c.id} style={{ gap: t.spacing.xs, marginLeft: c.parent ? t.spacing.xl : 0 }}>
          <Row style={{ flexWrap: 'wrap' }}>
            <Text style={{ color: t.colors.text, fontSize: t.type.small, fontWeight: '600' }}>{c.name}</Text>
            <Mono>{shortFingerprint(c.author)}</Mono>
            <Subtle>{formatDate(c.created_at)}</Subtle>
          </Row>
          <Text selectable style={{ color: t.colors.text, fontSize: t.type.body }}>{c.body}</Text>
          <Row>
            <Votes size={16} rating={c.rating} onVote={(v) => (fingerprint ? void social.voteComment(c, v) : needAccount())} />
            <Button kind="text" icon={Reply} label="Reply" onPress={() => (fingerprint ? setReplyingTo(c.parent ?? c.id) : needAccount())} />
            {fingerprint && (c.author === fingerprint || canModerate)
              ? <Pressable onPress={() => remove(c)} accessibilityRole="button" accessibilityLabel="Delete comment" style={{ minWidth: 44, minHeight: 44, alignItems: 'center', justifyContent: 'center' }}><Trash2 size={16} color={t.colors.textMuted} /></Pressable>
              : null}
          </Row>
          {replyingTo === (c.parent ?? c.id) && lastInThread(c, i) ? (
            <View style={{ marginLeft: c.parent ? 0 : t.spacing.xl }}>
              <CommentBox autoFocus placeholder="Write a reply" onCancel={() => setReplyingTo(null)} onSend={(b) => social.post(b, replyingTo)} />
            </View>
          ) : null}
        </View>
      ))}
    </View>
  );
}
