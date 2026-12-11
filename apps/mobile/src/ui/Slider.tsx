// A seek slider: dragging only moves the local position, and `onCommit` runs on release, as on
// desktop. Grabbing it stops the drawer and scroll views from taking the gesture.
import { useLayoutEffect, useRef, useState } from 'react';
import { PanResponder, View, type LayoutChangeEvent } from 'react-native';

import { useTheme } from '../theme/ThemeProvider';

interface Props {
  value: number;
  max: number;
  onCommit(value: number): void;
  onDrag?(value: number | null): void;
  label: string;
  color?: string;
  trackColor?: string;
}

export function Slider({ value, max, onCommit, onDrag, label, color, trackColor }: Props) {
  const t = useTheme();
  const [width, setWidth] = useState(0);
  const [dragging, setDragging] = useState<number | null>(null);
  // Gesture handlers outlive renders, so they read the latest values from here.
  const live = useRef({ width, max, onCommit, onDrag, startX: 0 });
  useLayoutEffect(() => { live.current = { ...live.current, width, max, onCommit, onDrag }; });

  const at = (x: number) => {
    const { width: w, max: m } = live.current;
    return w > 0 ? Math.min(m, Math.max(0, (x / w) * m)) : 0;
  };
  // Only creates handlers: `live` is read when a gesture happens, not during render.
  // eslint-disable-next-line react-hooks/refs
  const [responder] = useState(() => PanResponder.create({
    onStartShouldSetPanResponder: () => true,
    onMoveShouldSetPanResponder: () => true,
    onPanResponderTerminationRequest: () => false,
    onPanResponderGrant: (e) => {
      live.current.startX = e.nativeEvent.locationX;
      const v = at(live.current.startX);
      setDragging(v);
      live.current.onDrag?.(v);
    },
    onPanResponderMove: (_, g) => {
      const v = at(live.current.startX + g.dx);
      setDragging(v);
      live.current.onDrag?.(v);
    },
    onPanResponderRelease: (_, g) => {
      const v = at(live.current.startX + g.dx);
      setDragging(null);
      live.current.onDrag?.(null);
      live.current.onCommit(v);
    },
    onPanResponderTerminate: () => { setDragging(null); live.current.onDrag?.(null); },
  }));

  const shown = dragging ?? value;
  const fraction = max > 0 ? Math.min(1, shown / max) : 0;
  const active = color ?? t.colors.primary;
  return (
    <View
      {...responder.panHandlers}
      onLayout={(e: LayoutChangeEvent) => setWidth(e.nativeEvent.layout.width)}
      accessible
      accessibilityRole="adjustable"
      accessibilityLabel={label}
      accessibilityValue={{ min: 0, max: Math.round(max), now: Math.round(shown) }}
      accessibilityActions={[{ name: 'increment' }, { name: 'decrement' }]}
      onAccessibilityAction={(e) => onCommit(Math.min(max, Math.max(0, value + (e.nativeEvent.actionName === 'increment' ? 10 : -10))))}
      style={{ flex: 1, height: 32, justifyContent: 'center' }}
    >
      <View pointerEvents="none" style={{ height: 4, borderRadius: 2, backgroundColor: trackColor ?? t.colors.surfaceRaised }}>
        <View style={{ width: `${fraction * 100}%`, height: '100%', borderRadius: 2, backgroundColor: active }} />
      </View>
      <View pointerEvents="none" style={{ position: 'absolute', left: fraction * width - 7, width: 14, height: 14, borderRadius: 7, backgroundColor: active }} />
    </View>
  );
}
