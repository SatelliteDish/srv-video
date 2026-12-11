import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

import { resolveScheme, SCHEME_CHOICES, SCHEMES, type Colors } from '../src/theme/schemes';

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r, g, b] = channels.map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

describe.each(Object.entries(SCHEMES))('%s scheme', (_name, { colors }) => {
  const pairs: [keyof Colors, keyof Colors, number][] = [
    ['text', 'bg', 4.5], ['text', 'surface', 4.5], ['text', 'surfaceRaised', 4.5],
    ['textMuted', 'bg', 4.5], ['textMuted', 'surface', 4.5], ['textMuted', 'surfaceRaised', 3],
    ['onPrimary', 'primary', 4.5], ['onDanger', 'danger', 4.5],
    ['primary', 'bg', 3], ['primary', 'surface', 3], ['primary', 'primarySoft', 3],
    ['danger', 'surface', 3], ['success', 'surface', 3], ['warning', 'surface', 3], ['danger', 'surfaceRaised', 3], ['warning', 'surfaceRaised', 3],
    ['onVideo', 'videoBg', 4.5],
  ];
  test.each(pairs)('%s on %s is readable', (fg, bg, min) => {
    expect(contrast(colors[fg], colors[bg])).toBeGreaterThanOrEqual(min);
  });
});

test('every choice resolves to a scheme', () => {
  for (const { value } of SCHEME_CHOICES) {
    for (const device of ['light', 'dark', null] as const) expect(SCHEMES[resolveScheme(value, device)]).toBeDefined();
  }
  expect(resolveScheme('system', 'dark')).toBe('dark');
  expect(resolveScheme('system', 'light')).toBe('light');
  expect(resolveScheme('system', null)).toBe('light');
  expect(resolveScheme('sepia', 'dark')).toBe('sepia');
});

test('no literal colours outside src/theme', () => {
  const root = path.join(__dirname, '..');
  const files: string[] = [];
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const full = path.join(dir, name);
      if (statSync(full).isDirectory()) walk(full);
      else if (/\.tsx?$/.test(name)) files.push(full);
    }
  };
  walk(path.join(root, 'app'));
  walk(path.join(root, 'src'));
  const offenders = files
    .filter((f) => !f.includes(`${path.sep}src${path.sep}theme${path.sep}`))
    .filter((f) => /#[0-9a-fA-F]{3,8}\b(?!\w)|rgba?\(/.test(readFileSync(f, 'utf8').replace(/`#\$\{|'#'|`\$\{[^}]*\}#|#\$\{/g, '')));
  expect(offenders.map((f) => path.relative(root, f))).toEqual([]);
});
