// A picture from a feed, or a placeholder if there isn't one or it can't be loaded.
import { Image } from 'expo-image';
import { Film, Rss, type LucideIcon } from 'lucide-react-native';
import { View, type DimensionValue } from 'react-native';

import { useTheme } from '../theme/ThemeProvider';
import { useRemoteImage } from './images';

interface Props { url: string | null | undefined; width: DimensionValue; aspectRatio?: number; placeholder?: LucideIcon; localUri?: string | null; label?: string }

export function Thumb({ url, width, aspectRatio = 16 / 9, placeholder: Icon = Film, localUri, label }: Props) {
  const t = useTheme();
  const remote = useRemoteImage(localUri ? null : url);
  const uri = localUri ?? remote;
  return (
    <View accessibilityLabel={label} style={{ width, aspectRatio, borderRadius: t.radius.sm, overflow: 'hidden', backgroundColor: t.colors.surfaceRaised, alignItems: 'center', justifyContent: 'center' }}>
      {uri ? <Image source={{ uri }} style={{ width: '100%', height: '100%' }} contentFit="cover" /> : <Icon size={24} color={t.colors.textMuted} />}
    </View>
  );
}

export const FeedAvatar = ({ url, size = 72 }: { url: string | null | undefined; size?: number }) => (
  <Thumb url={url} width={size} aspectRatio={1} placeholder={Rss} />
);
