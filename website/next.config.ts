import type { NextConfig } from 'next';

const config: NextConfig = {
  // Plain files, with nothing to run.
  output: 'export',
  // So that it isn't taken for part of whatever folder it's in.
  turbopack: { root: import.meta.dirname },
  serverExternalPackages: ['shiki'],
  devIndicators: false,
};

export default config;
