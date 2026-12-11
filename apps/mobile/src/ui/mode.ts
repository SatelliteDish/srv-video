// Which half of the app is showing, and whether a video has taken over the screen.
import { create } from 'zustand';

export type Mode = 'watch' | 'host';

interface UiState {
  mode: Mode;
  fullscreen: boolean;
  /** Bumped by Refresh on Home, which also rebuilds Explore. */
  discovery: number;
  setMode(mode: Mode): void;
  setFullscreen(on: boolean): void;
  refreshDiscovery(): void;
}

export const useUi = create<UiState>((set) => ({
  mode: 'watch',
  fullscreen: false,
  discovery: 0,
  setMode: (mode) => set({ mode }),
  setFullscreen: (fullscreen) => set({ fullscreen }),
  refreshDiscovery: () => set((s) => ({ discovery: s.discovery + 1 })),
}));
