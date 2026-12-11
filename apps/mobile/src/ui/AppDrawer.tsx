// The desktop's sidebar: the mode's menu, scrolling above a fixed account panel.
import { useRouter } from 'expo-router';
import type { DrawerContentComponentProps } from 'expo-router/drawer';
import {
  ChevronDown, ChevronRight, Download, Film, Plus, Rss, Server, Settings as SettingsIcon, Shield, Upload, UserRound, Link2, type LucideIcon,
} from 'lucide-react-native';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Pressable, ScrollView, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useAccounts } from '../accounts/store';
import { useHostAnswering, useSelectedFeed } from '../host/hooks';
import { useHost } from '../host/store';
import { useUpload } from '../host/upload';
import { shortFingerprint } from '../protocol/ownerKey';
import { truncate } from '../protocol/format';
import { useTheme } from '../theme/ThemeProvider';
import { useDownloads } from '../watch/downloads';
import { feedProvider } from '../watch/feeds';
import { useFollows } from '../watch/follows';
import { Explorer, type ExploreFeed } from '../watch/recommend';
import { Button, SectionLabel, Subtle } from './kit';
import { useUi } from './mode';

const EXPLORE_PAGE = 8;

function MenuItem({ icon: Icon, label, hint, badge, onPress, dot }: { icon?: LucideIcon; label: string; hint?: string; badge?: string; dot?: string; onPress(): void }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} accessibilityRole="button" style={({ pressed }) => ({
      flexDirection: 'row', alignItems: 'center', gap: t.spacing.md, minHeight: 44, paddingVertical: t.spacing.xs, paddingHorizontal: t.spacing.md,
      borderRadius: t.radius.md, backgroundColor: pressed ? t.colors.surfaceRaised : 'transparent',
    })}>
      {Icon ? <Icon size={18} color={t.colors.textMuted} /> : null}
      <View style={{ flex: 1 }}>
        <Text numberOfLines={1} style={{ color: t.colors.text, fontSize: t.type.body }}>{label}</Text>
        {hint ? <Subtle numberOfLines={1}>{hint}</Subtle> : null}
      </View>
      {dot ? <View accessibilityLabel="Status" style={{ width: 10, height: 10, borderRadius: 5, backgroundColor: dot }} /> : null}
      {badge ? <View style={{ paddingHorizontal: t.spacing.sm, borderRadius: t.radius.pill, backgroundColor: t.colors.primarySoft }}><Text style={{ color: t.colors.primary, fontSize: t.type.caption }}>{badge}</Text></View> : null}
    </Pressable>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const t = useTheme();
  const [open, setOpen] = useState(true);
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <View>
      <Pressable onPress={() => setOpen(!open)} accessibilityRole="button" accessibilityState={{ expanded: open }} style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.xs, minHeight: 36, paddingHorizontal: t.spacing.md }}>
        <Chevron size={14} color={t.colors.textMuted} />
        <SectionLabel>{title}</SectionLabel>
      </Pressable>
      {open ? children : null}
    </View>
  );
}

const reason = (f: ExploreFeed) =>
  f.distance === 2 ? (f.recommendedBy === 1 ? 'Recommended by a feed you follow' : `Recommended by ${f.recommendedBy} feeds you follow`) : 'Recommended by feeds in Explore';

function WatchMenu({ go }: { go(path: string, params?: Record<string, string>): void }) {
  const t = useTheme();
  const follows = useFollows((s) => s.follows);
  const active = useDownloads((s) => Object.keys(s.active).length);
  const discovery = useUi((s) => s.discovery);
  const [explore, setExplore] = useState<ExploreFeed[]>([]);
  const [loading, setLoading] = useState(false);
  const [done, setDone] = useState(false);
  const explorer = useRef<Explorer | null>(null);
  const urls = follows.map((f) => f.url).join('\n');

  const more = async () => {
    const e = explorer.current;
    if (!e) return;
    setLoading(true);
    const page = await e.nextPage(EXPLORE_PAGE).catch(() => [] as ExploreFeed[]);
    if (explorer.current !== e) return;
    setExplore((old) => [...old, ...page]);
    setDone(e.isDone() || page.length === 0);
    setLoading(false);
  };

  useEffect(() => {
    // Rebuilt when what you follow changes, or on Refresh.
    explorer.current = new Explorer(urls === '' ? [] : urls.split('\n'), feedProvider);
    setExplore([]); // eslint-disable-line react-hooks/set-state-in-effect
    setDone(false);
    void more();
  }, [urls, discovery]);

  return (
    <>
      <MenuItem icon={Download} label="Downloads" badge={active > 0 ? String(active) : undefined} onPress={() => go('/downloads')} />
      <Section title="FOLLOWING">
        {follows.length === 0 ? <Subtle style={{ paddingHorizontal: t.spacing.md, paddingBottom: t.spacing.sm }}>Feeds you follow show up here.</Subtle> : null}
        {follows.map((f) => <MenuItem key={f.url} label={f.title} hint={f.description ? truncate(f.description, 40) : undefined} onPress={() => go('/feed', { url: f.url })} />)}
      </Section>
      <Section title="EXPLORE">
        {explore.map((f) => <MenuItem key={f.url} label={truncate(f.feed.title, 32)} hint={reason(f)} onPress={() => go('/feed', { url: f.url })} />)}
        {loading ? <Subtle style={{ paddingHorizontal: t.spacing.md }}>Looking for feeds…</Subtle> : null}
        {!loading && !done ? <Button kind="text" label="Load more" onPress={() => void more()} /> : null}
        {!loading && done && follows.length > 0 ? <Subtle style={{ paddingHorizontal: t.spacing.md }}>That's everything for now</Subtle> : null}
      </Section>
    </>
  );
}

function HostMenu({ go }: { go(path: string, params?: Record<string, string>): void }) {
  const t = useTheme();
  const url = useHost((s) => s.url);
  const select = useHost((s) => s.select);
  const answering = useHostAnswering();
  const { list, selected } = useSelectedFeed();
  const uploading = useUpload((s) => s.job);
  const [picking, setPicking] = useState(false);
  const dot = !url ? t.colors.textMuted : answering.isError ? t.colors.danger : answering.isSuccess ? t.colors.success : t.colors.warning;
  return (
    <>
      <SectionLabel style={{ paddingHorizontal: t.spacing.md, paddingTop: t.spacing.sm }}>POSTING TO</SectionLabel>
      <View style={{ flexDirection: 'row', alignItems: 'center' }}>
        <View style={{ flex: 1 }}>
          <MenuItem icon={Rss} label={selected?.title ?? 'No feeds yet'} onPress={() => setPicking(!picking)} />
        </View>
        <Pressable accessibilityRole="button" accessibilityLabel="New feed" onPress={() => go('/host/feed', { create: '1' })} style={{ width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }}>
          <Plus size={20} color={t.colors.primary} />
        </Pressable>
      </View>
      {picking ? list.map((f) => <MenuItem key={f.slug} label={`    ${f.title}`} onPress={() => { select(f.slug); setPicking(false); }} />) : null}
      <View style={{ height: 1, backgroundColor: t.colors.border, marginVertical: t.spacing.sm }} />
      <MenuItem icon={Film} label="Videos" onPress={() => go('/host/videos')} />
      <MenuItem icon={Upload} label="New video" badge={uploading ? 'Uploading' : undefined} onPress={() => go('/host/new')} />
      <MenuItem icon={Rss} label="Feed" onPress={() => go('/host/feed')} />
      <MenuItem icon={Shield} label="Access" onPress={() => go('/host/access')} />
      <MenuItem icon={Server} label="Server" dot={dot} onPress={() => go('/host/server')} />
      <MenuItem icon={Link2} label="Connection" onPress={() => go('/host/connection')} />
    </>
  );
}

export function AppDrawer({ navigation }: DrawerContentComponentProps) {
  const t = useTheme();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const mode = useUi((s) => s.mode);
  const active = useAccounts((s) => s.active);
  const go = (path: string, params?: Record<string, string>) => {
    navigation.closeDrawer();
    router.navigate({ pathname: path as never, params });
  };
  return (
    <View style={{ flex: 1, backgroundColor: t.colors.surface, paddingTop: insets.top, paddingBottom: insets.bottom }}>
      <ScrollView contentContainerStyle={{ padding: t.spacing.sm, gap: t.spacing.xs }}>
        {mode === 'watch' ? <WatchMenu go={go} /> : <HostMenu go={go} />}
      </ScrollView>
      <View style={{ borderTopWidth: 1, borderTopColor: t.colors.border, padding: t.spacing.sm }}>
        <MenuItem icon={SettingsIcon} label="Settings" onPress={() => go('/settings')} />
        <MenuItem
          icon={UserRound}
          label={active ? active.username ?? 'Anonymous' : 'No account'}
          hint={active ? shortFingerprint(active.fingerprint) : 'Watching anonymously'}
          onPress={() => go('/accounts')}
        />
      </View>
    </View>
  );
}
