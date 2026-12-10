/* eslint-disable react-hooks/immutability -- Assigning to a player's properties is expo-video's API. */
// The video player. Same behaviour as the desktop's: tap the picture to play or pause, seek on
// release, a quality list with no Auto, and a quality switch that keeps your place. A feed can
// never make it open a local file: `sources` are checked, and only the Downloads screen passes
// `localUri`.
import { useEvent, useEventListener } from 'expo';
import { VideoView, useVideoPlayer, type VideoSource as PlayerSource } from 'expo-video';
import * as ScreenOrientation from 'expo-screen-orientation';
import {
  Check, Download as DownloadIcon, Maximize, Minimize, Pause, Play, RotateCcw, Settings2, Volume2, VolumeX, X,
} from 'lucide-react-native';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, Modal, Platform, Pressable, StatusBar, Text, View } from 'react-native';

import { formatTime } from '../protocol/format';
import { qualities, isDynamic, type Quality } from '../protocol/qualities';
import type { VideoSource } from '../protocol/feed';
import { isWebUrl } from '../protocol/url';
import { useTheme } from '../theme/ThemeProvider';
import { IconButton, Subtle, Title } from '../ui/kit';
import { Slider } from '../ui/Slider';
import { appFetch } from '../api/clients';
import { fetchResolutions } from './fetch';

export type DownloadState = 'none' | 'hidden' | 'done' | { percent: number };

interface Props {
  sources?: VideoSource[];
  localUri?: string;
  title?: string;
  download?: { state: DownloadState; onStart(): void; onCancel(): void; onOpen(): void };
  fullscreen: boolean;
  onFullscreenChange(on: boolean): void;
}

// Muting carries over from one video to the next until the app closes, like volume on desktop.
let sessionMuted = false;

const IOS_UNPLAYABLE = ['video/webm', 'video/x-matroska'];
export const canPlay = (mime: string) => Platform.OS !== 'ios' || !IOS_UNPLAYABLE.includes(mime);

// expo-video needs telling: neither URL has a file extension.
const toSource = (q: Pick<Quality, 'url' | 'hls'>): PlayerSource => ({ uri: q.url, contentType: q.hls ? 'hls' : 'progressive' });

export function Player({ sources, localUri, title, download, fullscreen, onFullscreenChange }: Props) {
  const t = useTheme();
  const c = t.colors;
  const [resolutions, setResolutions] = useState<[number, number][]>([]);
  const options = useMemo(() => qualities((sources ?? []).filter((s) => isWebUrl(s.url)), resolutions), [sources, resolutions]);
  const original = options[0] ?? null;
  const initial: PlayerSource = localUri ? { uri: localUri } : original ? toSource(original) : null;
  const [selected, setSelected] = useState<string | null>(original?.url ?? null);
  const [picker, setPicker] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [scrub, setScrub] = useState<number | null>(null);
  const restore = useRef<{ time: number; playing: boolean; previous: Quality | null } | null>(null);
  const [switching, setSwitching] = useState(false);

  const player = useVideoPlayer(initial, (p) => {
    p.timeUpdateEventInterval = 0.25;
    p.muted = sessionMuted;
    p.play();
  });

  const { status, error } = useEvent(player, 'statusChange', { status: player.status, error: undefined });
  const { isPlaying } = useEvent(player, 'playingChange', { isPlaying: player.playing });
  const { muted } = useEvent(player, 'mutedChange', { muted: player.muted, volume: player.volume });
  const time = useEvent(player, 'timeUpdate', { currentTime: 0, bufferedPosition: 0, currentLiveTimestamp: null, currentOffsetFromLive: null }).currentTime;
  const [duration, setDuration] = useState(0);
  const [ended, setEnded] = useState(false);
  useEventListener(player, 'sourceLoad', ({ duration: d }) => {
    setDuration(d);
    const r = restore.current;
    if (r) {
      restore.current = null;
      setSwitching(false);
      player.currentTime = r.time;
      if (r.playing) player.play(); else player.pause();
    }
  });
  useEventListener(player, 'playToEnd', () => setEnded(true));

  // Sizes come from the host's playlist. Failing just means offering only the original.
  const hlsUrl = useMemo(() => sources?.find(isDynamic)?.url ?? null, [sources]);
  useEffect(() => {
    let live = true;
    if (hlsUrl && isWebUrl(hlsUrl)) void fetchResolutions(hlsUrl, appFetch).then((r) => { if (live) setResolutions(r); }).catch(() => undefined);
    return () => { live = false; };
  }, [hlsUrl]);

  useEffect(() => {
    if (status !== 'error') return;
    const r = restore.current;
    if (r?.previous) {
      // A failed switch goes back to what was playing, like the desktop keeping the old stream.
      const back = r.previous;
      restore.current = { ...r, previous: null };
      setSelected(back.url);
      setNotice("Couldn't switch to that quality.");
      void player.replaceAsync(toSource(back));
    } else if (r) {
      // Going back failed too, so there's nothing left to try.
      restore.current = null;
      setSwitching(false);
    }
  }, [status, player]);

  const pick = useCallback((q: Quality) => {
    setPicker(false);
    if (q.url === selected) return;
    setNotice(null);
    restore.current = { time: player.currentTime, playing: player.playing, previous: options.find((o) => o.url === selected) ?? null };
    setSwitching(true);
    setSelected(q.url);
    setEnded(false);
    void player.replaceAsync(toSource(q));
  }, [options, player, selected]);

  const toggle = useCallback(() => {
    if (ended) { player.currentTime = 0; setEnded(false); player.play(); }
    else if (player.playing) player.pause();
    else player.play();
  }, [ended, player]);

  const seek = useCallback((to: number) => { setEnded(false); player.currentTime = to; }, [player]);

  // Landscape videos turn the screen; portrait ones stay as they are.
  useEffect(() => {
    if (!fullscreen) return;
    const size = sources?.[0]?.dimensions;
    const landscape = !size || size[0] >= size[1];
    if (landscape) void ScreenOrientation.lockAsync(ScreenOrientation.OrientationLock.LANDSCAPE).catch(() => undefined);
    return () => { void ScreenOrientation.unlockAsync().catch(() => undefined); };
  }, [fullscreen, sources]);

  const failed = status === 'error' && !switching;
  const loading = status === 'loading';
  const shown = scrub ?? time;
  const Toggle = ended ? RotateCcw : isPlaying ? Pause : Play;
  const dl = download?.state;

  return (
    <View style={fullscreen ? { flex: 1, backgroundColor: c.videoBg } : { backgroundColor: c.videoBg }}>
      {fullscreen ? <StatusBar hidden /> : null}
      <Pressable onPress={toggle} accessibilityRole="button" accessibilityLabel={isPlaying ? 'Pause' : 'Play'}
        style={fullscreen ? { flex: 1 } : { width: '100%', aspectRatio: 16 / 9 }}>
        <VideoView player={player} style={{ flex: 1 }} contentFit="contain" nativeControls={false} accessibilityLabel={title} pointerEvents="none" />
        {loading ? <View pointerEvents="none" style={{ position: 'absolute', inset: 0, alignItems: 'center', justifyContent: 'center' }}><ActivityIndicator color={c.onVideo} size="large" /></View> : null}
        {failed ? (
          <View pointerEvents="none" style={{ position: 'absolute', inset: 0, alignItems: 'center', justifyContent: 'center', padding: t.spacing.lg }}>
            <Text style={{ color: c.onVideo, textAlign: 'center' }}>{error?.message ? `This video can't be played: ${error.message}` : "This video can't be played."}</Text>
          </View>
        ) : null}
      </Pressable>
      {notice ? <Text accessibilityLiveRegion="polite" style={{ color: c.onVideo, fontSize: t.type.caption, paddingHorizontal: t.spacing.md, paddingTop: t.spacing.xs }}>{notice}</Text> : null}
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.sm, paddingHorizontal: t.spacing.md }}>
        <Text style={{ color: c.onVideo, fontFamily: 'monospace', fontSize: t.type.caption }}>{formatTime(shown)}</Text>
        <Slider label="Seek" value={shown} max={duration} onCommit={seek} onDrag={setScrub} color={c.onVideo} trackColor={c.videoTrack} />
        <Text style={{ color: c.onVideo, fontFamily: 'monospace', fontSize: t.type.caption }}>{formatTime(duration)}</Text>
      </View>
      <View style={{ flexDirection: 'row', alignItems: 'center', paddingHorizontal: t.spacing.xs }}>
        <IconButton icon={Toggle} label={ended ? 'Replay' : isPlaying ? 'Pause' : 'Play'} color={c.onVideo} onPress={toggle} />
        <IconButton icon={muted ? VolumeX : Volume2} label={muted ? 'Unmute' : 'Mute'} color={c.onVideo} onPress={() => { sessionMuted = !player.muted; player.muted = sessionMuted; }} />
        <View style={{ flex: 1 }} />
        {options.length > 1 ? <IconButton icon={Settings2} label="Quality" color={c.onVideo} onPress={() => setPicker(true)} /> : null}
        {download && dl === 'none' ? <IconButton icon={DownloadIcon} label="Download" color={c.onVideo} onPress={download.onStart} /> : null}
        {download && typeof dl === 'object' ? (
          <Pressable onPress={download.onCancel} accessibilityRole="button" accessibilityLabel={`Cancel download, ${dl.percent}%`} style={{ minWidth: 44, height: 44, alignItems: 'center', justifyContent: 'center', flexDirection: 'row', gap: 2 }}>
            <Text style={{ color: c.onVideo, fontSize: t.type.caption }}>{dl.percent}%</Text>
            <X size={16} color={c.onVideo} />
          </Pressable>
        ) : null}
        {download && dl === 'done' ? <IconButton icon={Check} label="Downloaded. Open downloads" color={c.success} onPress={download.onOpen} /> : null}
        <IconButton icon={fullscreen ? Minimize : Maximize} label={fullscreen ? 'Exit fullscreen' : 'Fullscreen'} color={c.onVideo} onPress={() => onFullscreenChange(!fullscreen)} />
      </View>

      <Modal visible={picker} transparent animationType="fade" onRequestClose={() => setPicker(false)} supportedOrientations={['portrait', 'landscape']}>
        <Pressable accessibilityLabel="Close" onPress={() => setPicker(false)} style={{ flex: 1, backgroundColor: c.scrim, justifyContent: 'flex-end' }}>
          <View style={{ backgroundColor: c.surface, padding: t.spacing.lg, borderTopLeftRadius: t.radius.lg, borderTopRightRadius: t.radius.lg, gap: t.spacing.xs }}>
            <Title>Quality</Title>
            {options.map((q) => (
              <Pressable key={q.url} onPress={() => pick(q)} accessibilityRole="radio" accessibilityState={{ checked: q.url === selected }}
                style={{ minHeight: 44, flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
                <Text style={{ color: c.text, fontSize: t.type.body }}>{q.label}</Text>
                {q.url === selected ? <Check size={18} color={c.primary} /> : null}
              </Pressable>
            ))}
            <Subtle>Lower qualities are made on request, so they can take a moment to start.</Subtle>
          </View>
        </Pressable>
      </Modal>
    </View>
  );
}
