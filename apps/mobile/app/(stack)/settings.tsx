import { ScrollView, View } from 'react-native';

import { SCHEME_CHOICES, SCHEMES, resolveScheme } from '../../src/theme/schemes';
import { useTheme } from '../../src/theme/ThemeProvider';
import { Card, Heading, RadioRow, SectionLabel } from '../../src/ui/kit';

export default function Settings() {
  const t = useTheme();
  return (
    <ScrollView contentContainerStyle={{ padding: t.spacing.lg, gap: t.spacing.lg }}>
      <Heading>Settings</Heading>
      <View style={{ gap: t.spacing.sm }}>
        <SectionLabel>APPEARANCE</SectionLabel>
        <Card>
          {SCHEME_CHOICES.map((c) => {
            const preview = SCHEMES[resolveScheme(c.value, null)].colors;
            return (
              <View key={c.value} style={{ flexDirection: 'row', alignItems: 'center', gap: t.spacing.md }}>
                <View style={{ flex: 1 }}>
                  <RadioRow label={c.label} hint={c.hint} selected={t.choice === c.value} onPress={() => t.setChoice(c.value)} />
                </View>
                {c.value === 'system' ? null : (
                  <View accessibilityElementsHidden importantForAccessibility="no-hide-descendants" style={{ flexDirection: 'row', borderRadius: t.radius.sm, overflow: 'hidden', borderWidth: 1, borderColor: t.colors.border }}>
                    {[preview.bg, preview.surfaceRaised, preview.primary].map((color) => <View key={color} style={{ width: 16, height: 24, backgroundColor: color }} />)}
                  </View>
                )}
              </View>
            );
          })}
        </Card>
      </View>
    </ScrollView>
  );
}
