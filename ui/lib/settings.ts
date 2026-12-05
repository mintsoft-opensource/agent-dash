export type Theme = 'phosphor' | 'amber' | 'matrix';
export type Appearance = 'system' | 'light' | 'dark';

export interface Settings {
  intervalMs: number;
  theme: Theme;
  appearance: Appearance;
  scanlines: boolean;
  notifyWaiting: boolean;
  notifyFinished: boolean;
}

export const THEMES: Theme[] = ['phosphor', 'amber', 'matrix'];
export const APPEARANCES: Appearance[] = ['system', 'light', 'dark'];
export const INTERVALS = [1000, 2000, 5000, 10000];

const STORAGE_KEY = 'agent-gui.settings';

export const DEFAULT_SETTINGS: Settings = {
  intervalMs: 2000,
  theme: 'phosphor',
  appearance: 'system',
  scanlines: true,
  notifyWaiting: true,
  notifyFinished: true,
};

export function sanitize(input: unknown): Settings {
  const raw = (input && typeof input === 'object' ? input : {}) as Partial<Record<keyof Settings, unknown>>;
  const flag = (value: unknown, fallback: boolean) => (typeof value === 'boolean' ? value : fallback);
  const pick = <T>(value: unknown, allowed: readonly T[], fallback: T): T => (allowed.includes(value as T) ? (value as T) : fallback);
  return {
    intervalMs: pick(raw.intervalMs, INTERVALS, DEFAULT_SETTINGS.intervalMs),
    theme: pick(raw.theme, THEMES, DEFAULT_SETTINGS.theme),
    appearance: pick(raw.appearance, APPEARANCES, DEFAULT_SETTINGS.appearance),
    scanlines: flag(raw.scanlines, DEFAULT_SETTINGS.scanlines),
    notifyWaiting: flag(raw.notifyWaiting, DEFAULT_SETTINGS.notifyWaiting),
    notifyFinished: flag(raw.notifyFinished, DEFAULT_SETTINGS.notifyFinished),
  };
}

let current: Settings = DEFAULT_SETTINGS;
let loaded = false;
const listeners = new Set<() => void>();

export function getSettings(): Settings {
  if (!loaded && typeof window !== 'undefined') {
    loaded = true;
    try {
      current = sanitize(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}'));
    } catch {
      current = DEFAULT_SETTINGS;
    }
  }
  return current;
}

export function getServerSettings(): Settings {
  return DEFAULT_SETTINGS;
}

export function updateSettings(patch: Partial<Settings>): void {
  current = sanitize({ ...getSettings(), ...patch });
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(current));
  } catch {}
  listeners.forEach((listener) => listener());
}

export function subscribeSettings(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
