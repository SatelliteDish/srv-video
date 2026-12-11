// The desktop's top bar: the sidebar button, what you're doing, and the switch between modes.
import { useNavigation, useRouter } from 'expo-router';
import { DrawerActions } from 'expo-router/react-navigation';
import { ArrowLeft, Eye, Menu, Server } from 'lucide-react-native';
import { Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useTheme } from '../theme/ThemeProvider';
import { IconButton } from './kit';
import { useUi } from './mode';

export function TopBar({ canGoBack }: { canGoBack: boolean }) {
  const t = useTheme();
  const nav = useNavigation();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const mode = useUi((s) => s.mode);
  const setMode = useUi((s) => s.setMode);
  const switchMode = () => {
    const next = mode === 'watch' ? 'host' : 'watch';
    setMode(next);
    if (router.canDismiss()) router.dismissAll();
    router.replace(next === 'watch' ? '/' : '/host/videos');
  };
  return (
    <View style={{ paddingTop: insets.top, backgroundColor: t.colors.surface, borderBottomWidth: 1, borderBottomColor: t.colors.border }}>
      <View style={{ flexDirection: 'row', alignItems: 'center', minHeight: 48, paddingHorizontal: t.spacing.xs }}>
        <IconButton icon={Menu} label="Open menu" onPress={() => nav.dispatch(DrawerActions.toggleDrawer())} />
        {canGoBack ? <IconButton icon={ArrowLeft} label="Back" onPress={() => router.back()} /> : null}
        <Text accessibilityRole="header" style={{ flex: 1, color: t.colors.text, fontSize: t.type.subtitle, fontWeight: '600', marginLeft: t.spacing.xs }}>
          {mode === 'watch' ? 'Watching' : 'Hosting'}
        </Text>
        <IconButton icon={mode === 'watch' ? Server : Eye} label={mode === 'watch' ? 'Switch to hosting' : 'Switch to watching'} onPress={switchMode} />
      </View>
    </View>
  );
}
