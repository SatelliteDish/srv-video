import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import { useColorScheme } from 'react-native';

import { getSetting, setSetting } from '../db/settings';
import { radius, resolveScheme, SCHEME_CHOICES, SCHEMES, spacing, type, type Colors, type SchemeChoice } from './schemes';

export interface Theme {
  colors: Colors;
  spacing: typeof spacing;
  radius: typeof radius;
  type: typeof type;
  statusBar: 'light' | 'dark';
  choice: SchemeChoice;
  setChoice(choice: SchemeChoice): void;
}

const ThemeContext = createContext<Theme | null>(null);
const SETTING = 'theme';

function savedChoice(): SchemeChoice {
  const saved = getSetting(SETTING);
  return SCHEME_CHOICES.some((c) => c.value === saved) ? (saved as SchemeChoice) : 'system';
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  // Read synchronously, so the first frame is already in the right colours.
  const [choice, setChoiceState] = useState<SchemeChoice>(savedChoice);
  const device = useColorScheme();
  const setChoice = useCallback((next: SchemeChoice) => {
    setChoiceState(next);
    setSetting(SETTING, next);
  }, []);
  const value = useMemo<Theme>(() => {
    const scheme = SCHEMES[resolveScheme(choice, device)];
    return { colors: scheme.colors, statusBar: scheme.statusBar, spacing, radius, type, choice, setChoice };
  }, [choice, device, setChoice]);
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): Theme {
  const theme = useContext(ThemeContext);
  if (!theme) throw new Error('useTheme needs a ThemeProvider');
  return theme;
}
