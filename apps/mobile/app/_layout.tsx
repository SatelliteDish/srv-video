import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import * as SplashScreen from 'expo-splash-screen';
import { StatusBar } from 'expo-status-bar';
import { Drawer } from 'expo-router/drawer';
import { useEffect, useState } from 'react';
import { KeyboardAvoidingView } from 'react-native';
import { GestureHandlerRootView } from 'react-native-gesture-handler';

import { useAccounts } from '../src/accounts/store';
import { useHost } from '../src/host/store';
import { ThemeProvider, useTheme } from '../src/theme/ThemeProvider';
import { AppDrawer } from '../src/ui/AppDrawer';
import { useUi } from '../src/ui/mode';
import { useDownloads } from '../src/watch/downloads';
import { useFollows } from '../src/watch/follows';
import { feedProvider } from '../src/watch/feeds';
import { warm } from '../src/watch/recommend';

void SplashScreen.preventAutoHideAsync();
const queryClient = new QueryClient();

function Shell() {
  const t = useTheme();
  const fullscreen = useUi((s) => s.fullscreen);
  return (
    <>
      <StatusBar style={t.statusBar === 'light' ? 'light' : 'dark'} />
      <Drawer
        drawerContent={(props) => <AppDrawer {...props} />}
        screenOptions={{ headerShown: false, swipeEnabled: !fullscreen, swipeEdgeWidth: 32, drawerStyle: { width: 290 } }}
      >
        <Drawer.Screen name="(stack)" />
      </Drawer>
    </>
  );
}

export default function RootLayout() {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    useFollows.getState().load();
    useDownloads.getState().load();
    useHost.getState().load();
    void useAccounts.getState().load().catch(() => undefined).finally(() => {
      setReady(true);
      void SplashScreen.hideAsync();
      // Refreshes feeds in the background, so recommendations are quick.
      void warm(useFollows.getState().follows.map((f) => f.url), feedProvider).catch(() => undefined);
    });
  }, []);
  if (!ready) return null;
  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
      <ThemeProvider>
        <QueryClientProvider client={queryClient}>
          <KeyboardAvoidingView behavior="padding" style={{ flex: 1 }}>
            <Shell />
          </KeyboardAvoidingView>
        </QueryClientProvider>
      </ThemeProvider>
    </GestureHandlerRootView>
  );
}
