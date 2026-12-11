// An editable list of srv links. Each is checked before it's added, by fetching it.
import { Plus, X } from 'lucide-react-native';
import { useState } from 'react';
import { View } from 'react-native';

import { useTheme } from '../theme/ThemeProvider';
import { IconButton, Input, Mono, Row, Subtle } from '../ui/kit';
import { watchDeps } from '../watch/feeds';
import { checkLink, MAX_RELATED, type LinkKind } from './links';

export function LinkList({ kind, links, onChange }: { kind: LinkKind; links: string[]; onChange(links: string[]): void }) {
  const t = useTheme();
  const [input, setInput] = useState('');
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const add = async () => {
    if (input.trim() === '' || checking) return;
    if (links.length >= MAX_RELATED) { setError(`At most ${MAX_RELATED} links`); return; }
    setChecking(true);
    setError(null);
    try {
      const link = await checkLink(kind, input, watchDeps);
      if (!links.includes(link)) onChange([...links, link]);
      setInput('');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    setChecking(false);
  };
  return (
    <View style={{ gap: t.spacing.xs }}>
      {links.map((link) => (
        <Row key={link}>
          <Mono numberOfLines={1} style={{ flex: 1 }}>{link}</Mono>
          <IconButton icon={X} size={18} label={`Remove ${link}`} onPress={() => onChange(links.filter((l) => l !== link))} />
        </Row>
      ))}
      <Row>
        <Input style={{ flex: 1 }} value={input} onChangeText={(v) => { setInput(v); setError(null); }} onSubmitEditing={() => void add()}
          placeholder={kind === 'feeds' ? 'A feed URL' : 'An srv video link'} accessibilityLabel={kind === 'feeds' ? 'Add a feed URL' : 'Add a video link'}
          autoCapitalize="none" autoCorrect={false} keyboardType="url" />
        <IconButton icon={Plus} label="Add link" disabled={checking || input.trim() === ''} onPress={() => void add()} />
      </Row>
      {checking ? <Subtle>Checking…</Subtle> : null}
      {error ? <Subtle style={{ color: t.colors.danger }}>{error}</Subtle> : null}
    </View>
  );
}
