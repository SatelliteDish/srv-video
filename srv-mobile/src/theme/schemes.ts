// Colour schemes. To add one: add an object here and a label in SCHEME_CHOICES. Nothing outside
// src/theme uses a literal colour, so that's all it takes.
export interface Colors {
  bg: string;
  surface: string;
  surfaceRaised: string;
  border: string;
  text: string;
  textMuted: string;
  primary: string;
  onPrimary: string;
  primarySoft: string;
  danger: string;
  onDanger: string;
  success: string;
  warning: string;
  /** Behind and over video, whatever the scheme. */
  videoBg: string;
  onVideo: string;
  videoTrack: string;
  scrim: string;
}

export type SchemeName = 'light' | 'dark' | 'midnight' | 'sepia';
export type SchemeChoice = SchemeName | 'system';

export const SCHEMES: Record<SchemeName, { colors: Colors; statusBar: 'light' | 'dark' }> = {
  light: {
    statusBar: 'dark',
    colors: {
      bg: '#F5F6F8', surface: '#FFFFFF', surfaceRaised: '#ECEEF2', border: '#D5D8DF',
      text: '#1A1D23', textMuted: '#5B6270',
      primary: '#2460D9', onPrimary: '#FFFFFF', primarySoft: '#DFE8FB',
      danger: '#C42B2B', onDanger: '#FFFFFF', success: '#1B7F3F', warning: '#8F5B00',
      videoBg: '#000000', onVideo: '#FFFFFF', videoTrack: 'rgba(255,255,255,0.3)', scrim: 'rgba(10,12,16,0.5)',
    },
  },
  dark: {
    statusBar: 'light',
    colors: {
      bg: '#14161A', surface: '#1D2026', surfaceRaised: '#292D35', border: '#3A3F49',
      text: '#ECEEF2', textMuted: '#A2A8B4',
      primary: '#6C9BF5', onPrimary: '#0C1526', primarySoft: '#243456',
      danger: '#F07070', onDanger: '#2A0B0B', success: '#59C983', warning: '#E9B44C',
      videoBg: '#000000', onVideo: '#FFFFFF', videoTrack: 'rgba(255,255,255,0.3)', scrim: 'rgba(0,0,0,0.6)',
    },
  },
  midnight: {
    statusBar: 'light',
    colors: {
      bg: '#000000', surface: '#0D0E11', surfaceRaised: '#1A1C21', border: '#2B2E35',
      text: '#F2F3F5', textMuted: '#9EA3AE',
      primary: '#8AB0FF', onPrimary: '#071022', primarySoft: '#1A2747',
      danger: '#FF8080', onDanger: '#2A0505', success: '#62D68D', warning: '#F0BC55',
      videoBg: '#000000', onVideo: '#FFFFFF', videoTrack: 'rgba(255,255,255,0.3)', scrim: 'rgba(0,0,0,0.7)',
    },
  },
  sepia: {
    statusBar: 'dark',
    colors: {
      bg: '#F4ECDD', surface: '#FBF6EC', surfaceRaised: '#EADFCB', border: '#D3C5AB',
      text: '#2F2719', textMuted: '#675A44',
      primary: '#8A4B14', onPrimary: '#FFFFFF', primarySoft: '#EBD9C0',
      danger: '#A8321F', onDanger: '#FFFFFF', success: '#3D6B2A', warning: '#855A08',
      videoBg: '#000000', onVideo: '#FFFFFF', videoTrack: 'rgba(255,255,255,0.3)', scrim: 'rgba(40,30,15,0.5)',
    },
  },
};

export const SCHEME_CHOICES: { value: SchemeChoice; label: string; hint: string }[] = [
  { value: 'system', label: 'System', hint: "Follows your device's light or dark setting" },
  { value: 'light', label: 'Light', hint: 'Clean and bright' },
  { value: 'dark', label: 'Dark', hint: 'Easy on the eyes' },
  { value: 'midnight', label: 'Midnight', hint: 'True black, for OLED screens' },
  { value: 'sepia', label: 'Sepia', hint: 'Warm paper tones' },
];

export function resolveScheme(choice: SchemeChoice, device: string | null | undefined): SchemeName {
  return choice === 'system' ? (device === 'dark' ? 'dark' : 'light') : choice;
}

export const spacing = { xs: 4, sm: 8, md: 12, lg: 16, xl: 24, xxl: 32 } as const;
export const radius = { sm: 6, md: 10, lg: 16, pill: 999 } as const;
export const type = {
  caption: 12, small: 13, body: 15, subtitle: 17, title: 20, heading: 24,
} as const;
