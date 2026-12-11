// Shared widgets, the counterpart of the desktop's ui.rs. Colours only ever come from the theme.
import type { LucideIcon } from 'lucide-react-native';
import { AlertTriangle, Check } from 'lucide-react-native';
import type { ReactNode } from 'react';
import {
  ActivityIndicator, Pressable, StyleSheet, Text, TextInput, View,
  type PressableProps, type StyleProp, type TextInputProps, type TextProps, type ViewStyle,
} from 'react-native';

import { useTheme } from '../theme/ThemeProvider';

export const Heading = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text accessibilityRole="header" {...props} style={[{ color: t.colors.text, fontSize: t.type.heading, fontWeight: '700' }, style]} />;
};
export const Title = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text {...props} style={[{ color: t.colors.text, fontSize: t.type.subtitle, fontWeight: '600' }, style]} />;
};
export const Body = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text {...props} style={[{ color: t.colors.text, fontSize: t.type.body }, style]} />;
};
export const Subtle = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text {...props} style={[{ color: t.colors.textMuted, fontSize: t.type.small }, style]} />;
};
export const Mono = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text {...props} style={[{ color: t.colors.textMuted, fontSize: t.type.caption, fontFamily: 'monospace' }, style]} />;
};
export const SectionLabel = ({ style, ...props }: TextProps) => {
  const t = useTheme();
  return <Text {...props} style={[{ color: t.colors.textMuted, fontSize: t.type.caption, fontWeight: '700', letterSpacing: 0.8 }, style]} />;
};

type ButtonKind = 'primary' | 'secondary' | 'danger' | 'text';

interface ButtonProps extends Omit<PressableProps, 'children' | 'style'> {
  label: string;
  kind?: ButtonKind;
  icon?: LucideIcon;
  busy?: boolean;
  style?: StyleProp<ViewStyle>;
}

export function Button({ label, kind = 'secondary', icon: Icon, busy, disabled, style, ...props }: ButtonProps) {
  const t = useTheme();
  const palette: Record<ButtonKind, { bg: string; fg: string }> = {
    primary: { bg: t.colors.primary, fg: t.colors.onPrimary },
    secondary: { bg: t.colors.surfaceRaised, fg: t.colors.text },
    danger: { bg: t.colors.danger, fg: t.colors.onDanger },
    text: { bg: 'transparent', fg: t.colors.primary },
  };
  const { bg, fg } = palette[kind];
  const off = disabled || busy;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled: !!off, busy: !!busy }}
      disabled={off}
      {...props}
      style={({ pressed }) => [{
        flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: t.spacing.sm,
        minHeight: 44, paddingHorizontal: t.spacing.lg, borderRadius: t.radius.md, backgroundColor: bg,
        opacity: off ? 0.5 : pressed ? 0.8 : 1,
      }, style]}
    >
      {busy ? <ActivityIndicator size="small" color={fg} /> : Icon ? <Icon size={18} color={fg} /> : null}
      <Text style={{ color: fg, fontSize: t.type.body, fontWeight: '600' }}>{label}</Text>
    </Pressable>
  );
}

interface IconButtonProps extends Omit<PressableProps, 'children' | 'style'> {
  icon: LucideIcon;
  label: string;
  color?: string;
  size?: number;
  style?: StyleProp<ViewStyle>;
}

/** Always at least 44 points square, whatever the icon size. */
export function IconButton({ icon: Icon, label, color, size = 22, disabled, style, ...props }: IconButtonProps) {
  const t = useTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled: !!disabled }}
      hitSlop={4}
      disabled={disabled}
      {...props}
      style={({ pressed }) => [{ width: 44, height: 44, alignItems: 'center', justifyContent: 'center', opacity: disabled ? 0.4 : pressed ? 0.6 : 1 }, style]}
    >
      <Icon size={size} color={color ?? t.colors.text} />
    </Pressable>
  );
}

export function Card({ children, style }: { children: ReactNode; style?: StyleProp<ViewStyle> }) {
  const t = useTheme();
  return <View style={[{ backgroundColor: t.colors.surface, borderRadius: t.radius.md, padding: t.spacing.md, borderWidth: StyleSheet.hairlineWidth, borderColor: t.colors.border }, style]}>{children}</View>;
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  const t = useTheme();
  return (
    <View style={{ gap: t.spacing.xs }}>
      <Text style={{ color: t.colors.text, fontSize: t.type.small, fontWeight: '600' }}>{label}</Text>
      {children}
      {hint ? <Subtle>{hint}</Subtle> : null}
    </View>
  );
}

export function Input({ style, ...props }: TextInputProps) {
  const t = useTheme();
  return (
    <TextInput
      placeholderTextColor={t.colors.textMuted}
      selectionColor={t.colors.primary}
      {...props}
      style={[{
        color: t.colors.text, backgroundColor: t.colors.surface, borderColor: t.colors.border, borderWidth: 1,
        borderRadius: t.radius.md, paddingHorizontal: t.spacing.md, paddingVertical: t.spacing.sm, minHeight: 44, fontSize: t.type.body,
      }, props.multiline ? { minHeight: 96, textAlignVertical: 'top' } : null, style]}
    />
  );
}

export function Notice({ kind = 'error', message, action }: { kind?: 'error' | 'ok' | 'warning'; message: string; action?: ReactNode }) {
  const t = useTheme();
  const color = kind === 'ok' ? t.colors.success : kind === 'warning' ? t.colors.warning : t.colors.danger;
  const Icon = kind === 'ok' ? Check : AlertTriangle;
  return (
    <View accessibilityLiveRegion="polite" style={{ flexDirection: 'row', gap: t.spacing.sm, alignItems: 'center', padding: t.spacing.md, borderRadius: t.radius.md, backgroundColor: t.colors.surfaceRaised }}>
      <Icon size={18} color={color} />
      <Text style={{ color: t.colors.text, fontSize: t.type.small, flex: 1 }}>{message}</Text>
      {action}
    </View>
  );
}

export function EmptyState({ icon: Icon, message, hint, action }: { icon: LucideIcon; message: string; hint?: string; action?: ReactNode }) {
  const t = useTheme();
  return (
    <View style={{ alignItems: 'center', justifyContent: 'center', padding: t.spacing.xxl, gap: t.spacing.md }}>
      <Icon size={40} color={t.colors.textMuted} />
      <Title style={{ textAlign: 'center' }}>{message}</Title>
      {hint ? <Subtle style={{ textAlign: 'center' }}>{hint}</Subtle> : null}
      {action}
    </View>
  );
}

export function Loading({ message }: { message?: string }) {
  const t = useTheme();
  return (
    <View style={{ alignItems: 'center', padding: t.spacing.xl, gap: t.spacing.md }}>
      <ActivityIndicator color={t.colors.primary} />
      {message ? <Subtle>{message}</Subtle> : null}
    </View>
  );
}

export function ProgressBar({ fraction }: { fraction: number }) {
  const t = useTheme();
  const pct = Math.min(1, Math.max(0, fraction));
  return (
    <View
      accessibilityRole="progressbar"
      accessibilityValue={{ min: 0, max: 100, now: Math.round(pct * 100) }}
      style={{ height: 6, borderRadius: t.radius.pill, backgroundColor: t.colors.surfaceRaised, overflow: 'hidden' }}
    >
      <View style={{ width: `${pct * 100}%`, height: '100%', backgroundColor: t.colors.primary }} />
    </View>
  );
}

export function Row({ children, style }: { children: ReactNode; style?: StyleProp<ViewStyle> }) {
  const t = useTheme();
  return <View style={[{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.sm }, style]}>{children}</View>;
}

export function Chip({ label, onPress, selected }: { label: string; onPress?: () => void; selected?: boolean }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} disabled={!onPress} accessibilityRole={onPress ? 'button' : 'text'} accessibilityState={{ selected: !!selected }}
      style={{ paddingHorizontal: t.spacing.sm + 2, paddingVertical: t.spacing.xs, borderRadius: t.radius.pill, backgroundColor: selected ? t.colors.primarySoft : t.colors.surfaceRaised }}>
      <Text style={{ color: selected ? t.colors.primary : t.colors.textMuted, fontSize: t.type.caption }}>{label}</Text>
    </Pressable>
  );
}

export function RadioRow({ label, hint, selected, onPress, disabled }: { label: string; hint?: string; selected: boolean; onPress: () => void; disabled?: boolean }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} disabled={disabled} accessibilityRole="radio" accessibilityState={{ checked: selected, disabled: !!disabled }}
      style={{ flexDirection: 'row', gap: t.spacing.md, alignItems: 'center', paddingVertical: t.spacing.sm, minHeight: 44, opacity: disabled ? 0.5 : 1 }}>
      <View style={{ width: 20, height: 20, borderRadius: 10, borderWidth: 2, borderColor: selected ? t.colors.primary : t.colors.border, alignItems: 'center', justifyContent: 'center' }}>
        {selected ? <View style={{ width: 10, height: 10, borderRadius: 5, backgroundColor: t.colors.primary }} /> : null}
      </View>
      <View style={{ flex: 1 }}>
        <Body>{label}</Body>
        {hint ? <Subtle>{hint}</Subtle> : null}
      </View>
    </Pressable>
  );
}

export function CheckRow({ label, checked, onPress, disabled }: { label: string; checked: boolean; onPress: () => void; disabled?: boolean }) {
  const t = useTheme();
  return (
    <Pressable onPress={onPress} disabled={disabled} accessibilityRole="checkbox" accessibilityState={{ checked, disabled: !!disabled }}
      style={{ flexDirection: 'row', gap: t.spacing.md, alignItems: 'center', paddingVertical: t.spacing.sm, minHeight: 44, opacity: disabled ? 0.5 : 1 }}>
      <View style={{ width: 20, height: 20, borderRadius: t.radius.sm, borderWidth: 2, borderColor: checked ? t.colors.primary : t.colors.border, backgroundColor: checked ? t.colors.primary : 'transparent', alignItems: 'center', justifyContent: 'center' }}>
        {checked ? <Check size={14} color={t.colors.onPrimary} /> : null}
      </View>
      <Body style={{ flex: 1 }}>{label}</Body>
    </Pressable>
  );
}
