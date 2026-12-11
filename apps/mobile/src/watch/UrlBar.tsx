// The box at the top of every Watch page: paste a feed URL or a video link to open it.
import { useRouter } from 'expo-router';
import { Search } from 'lucide-react-native';
import { useState } from 'react';
import { View } from 'react-native';

import { parseVideoRef, formatVideoRef } from '../protocol/links';
import { isWebUrl, withScheme } from '../protocol/url';
import { useTheme } from '../theme/ThemeProvider';
import { IconButton, Input, Subtle } from '../ui/kit';

export function UrlBar() {
  const t = useTheme();
  const router = useRouter();
  const [value, setValue] = useState('');
  const [error, setError] = useState<string | null>(null);
  const open = () => {
    const input = value.trim();
    if (input === '') return;
    const url = withScheme(input);
    const ref = parseVideoRef(url);
    if (ref) router.push({ pathname: '/video', params: { ref: formatVideoRef(ref) } });
    else if (isWebUrl(url)) router.push({ pathname: '/feed', params: { url } });
    else { setError("That isn't a web address."); return; }
    setError(null);
    setValue('');
  };
  return (
    <View style={{ padding: t.spacing.sm, paddingBottom: 0, gap: t.spacing.xs }}>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.xs }}>
        <Input
          style={{ flex: 1 }}
          value={value}
          onChangeText={(v) => { setValue(v); setError(null); }}
          onSubmitEditing={open}
          placeholder="Paste a feed or video link"
          accessibilityLabel="Feed or video link"
          autoCapitalize="none"
          autoCorrect={false}
          keyboardType="url"
          returnKeyType="go"
        />
        <IconButton icon={Search} label="Open" onPress={open} disabled={value.trim() === ''} />
      </View>
      {error ? <Subtle style={{ color: t.colors.danger }}>{error}</Subtle> : null}
    </View>
  );
}
