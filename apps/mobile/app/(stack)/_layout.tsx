import { Stack } from 'expo-router';

import { useTheme } from '../../src/theme/ThemeProvider';
import { TopBar } from '../../src/ui/TopBar';
import { useUi } from '../../src/ui/mode';

export default function StackLayout() {
  const t = useTheme();
  const fullscreen = useUi((s) => s.fullscreen);
  return (
    <Stack
      screenOptions={{
        headerShown: !fullscreen,
        gestureEnabled: !fullscreen,
        contentStyle: { backgroundColor: t.colors.bg },
        header: ({ back }) => <TopBar canGoBack={!!back} />,
      }}
    />
  );
}
