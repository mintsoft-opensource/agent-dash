import { readStored } from './storage';

export type Theme = 'phosphor' | 'amber' | 'matrix';
export type Appearance = 'system' | 'light' | 'dark';
export type Density = 'comfortable' | 'compact';
/** `theme` keeps the theme's own selection colour. The presets stay away from the status colours. */
export type Accent = 'theme' | 'cyan' | 'magenta' | 'silver';
export type Language = 'en';

export interface Settings {
  intervalMs: number;
  theme: Theme;
  appearance: Appearance;
  scanlines: boolean;
  density: Density;
  /** Page zoom; the UI's text sizes are fixed, so this is the font size. */
  fontScale: number;
  accent: Accent;
  reduceMotion: boolean;
  language: Language;
  notifyWaiting: boolean;
  notifyFinished: boolean;
  /** Notify when a session's latest tool results failed `errorStreak` times in a row. */
  notifyErrors: boolean;
  /** Notify when a running session's estimated cost passes `costThreshold`. */
  notifyCost: boolean;
  /** Notify when today's or this month's estimated cost passes the budget's warning level or the budget. */
  notifyBudget: boolean;
  /** Seconds a turn must have worked before "finished" is worth a notification. */
  minBusySec: number;
  errorStreak: number;
  /** US dollars per session. */
  costThreshold: number;
  quietHours: boolean;
  /** Local time, "HH:MM". */
  quietFrom: string;
  quietTo: string;
  /** Play a short tone from the app with each notification. */
  chime: boolean;
  /** US dollars; 0 means no budget. */
  budgetDaily: number;
  budgetMonthly: number;
  /** Percent of a budget from which the cost is shown as a warning. */
  budgetWarnPercent: number;
  /** Sample CPU, memory, disks, network and the agents' processes on every refresh. */
  systemSampling: boolean;
  /** Show the CPU, memory and network strip on the Sessions tab. */
  systemStrip: boolean;
  /** Session sources (the `agent` of a session) that are switched off. */
  disabledSources: string[];
}

export const THEMES: Theme[] = ['phosphor', 'amber', 'matrix'];
export const APPEARANCES: Appearance[] = ['system', 'light', 'dark'];
export const DENSITIES: Density[] = ['comfortable', 'compact'];
export const ACCENTS: Accent[] = ['theme', 'cyan', 'magenta', 'silver'];
export const LANGUAGES: Language[] = ['en'];
export const INTERVALS = [1000, 2000, 5000, 10000];
export const FONT_SCALES = [0.9, 1, 1.1, 1.25];
export const MIN_BUSY_SECONDS = [10, 30, 60, 120, 300];
export const ERROR_STREAKS = [3, 5, 10];
export const BUDGET_WARN_PERCENTS = [50, 75, 90];
export const MAX_MONEY = 1_000_000;
/** Session sources the app can read. Other agent CLIs are not supported yet. */
export const SOURCES: { id: string; label: string; note: string }[] = [{ id: 'claude', label: 'Claude Code', note: 'Sessions, transcripts, skills and agents of the Claude Code folder' }];

const STORAGE_KEY = 'agent-dash.settings';
const LEGACY_STORAGE_KEY = 'agent-gui.settings';
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

export const DEFAULT_SETTINGS: Settings = {
  intervalMs: 2000,
  theme: 'phosphor',
  appearance: 'system',
  scanlines: true,
  density: 'comfortable',
  fontScale: 1,
  accent: 'theme',
  reduceMotion: false,
  language: 'en',
  notifyWaiting: true,
  notifyFinished: true,
  notifyErrors: false,
  notifyCost: false,
  notifyBudget: true,
  minBusySec: 30,
  errorStreak: 3,
  costThreshold: 20,
  quietHours: false,
  quietFrom: '22:00',
  quietTo: '08:00',
  chime: false,
  budgetDaily: 0,
  budgetMonthly: 0,
  budgetWarnPercent: 75,
  systemSampling: true,
  systemStrip: true,
  disabledSources: [],
};

/** An amount of money as typed by a person: a finite number from 0 to `MAX_MONEY`, in whole cents. */
export function money(value: unknown, fallback: number): number {
  const amount = typeof value === 'string' && value.trim() !== '' ? Number(value) : value;
  if (typeof amount !== 'number' || !Number.isFinite(amount) || amount < 0) return fallback;
  return Math.min(MAX_MONEY, Math.round(amount * 100) / 100);
}

export function sanitize(input: unknown): Settings {
  const raw = (input && typeof input === 'object' ? input : {}) as Partial<Record<keyof Settings, unknown>>;
  const base = DEFAULT_SETTINGS;
  const flag = (value: unknown, fallback: boolean) => (typeof value === 'boolean' ? value : fallback);
  const pick = <T>(value: unknown, allowed: readonly T[], fallback: T): T => (allowed.includes(value as T) ? (value as T) : fallback);
  const time = (value: unknown, fallback: string) => (typeof value === 'string' && TIME.test(value) ? value : fallback);
  const known = SOURCES.map((source) => source.id);
  return {
    intervalMs: pick(raw.intervalMs, INTERVALS, base.intervalMs),
    theme: pick(raw.theme, THEMES, base.theme),
    appearance: pick(raw.appearance, APPEARANCES, base.appearance),
    scanlines: flag(raw.scanlines, base.scanlines),
    density: pick(raw.density, DENSITIES, base.density),
    fontScale: pick(raw.fontScale, FONT_SCALES, base.fontScale),
    accent: pick(raw.accent, ACCENTS, base.accent),
    reduceMotion: flag(raw.reduceMotion, base.reduceMotion),
    language: pick(raw.language, LANGUAGES, base.language),
    notifyWaiting: flag(raw.notifyWaiting, base.notifyWaiting),
    notifyFinished: flag(raw.notifyFinished, base.notifyFinished),
    notifyErrors: flag(raw.notifyErrors, base.notifyErrors),
    notifyCost: flag(raw.notifyCost, base.notifyCost),
    notifyBudget: flag(raw.notifyBudget, base.notifyBudget),
    minBusySec: pick(raw.minBusySec, MIN_BUSY_SECONDS, base.minBusySec),
    errorStreak: pick(raw.errorStreak, ERROR_STREAKS, base.errorStreak),
    costThreshold: money(raw.costThreshold, base.costThreshold) || base.costThreshold,
    quietHours: flag(raw.quietHours, base.quietHours),
    quietFrom: time(raw.quietFrom, base.quietFrom),
    quietTo: time(raw.quietTo, base.quietTo),
    chime: flag(raw.chime, base.chime),
    budgetDaily: money(raw.budgetDaily, base.budgetDaily),
    budgetMonthly: money(raw.budgetMonthly, base.budgetMonthly),
    budgetWarnPercent: pick(raw.budgetWarnPercent, BUDGET_WARN_PERCENTS, base.budgetWarnPercent),
    systemSampling: flag(raw.systemSampling, base.systemSampling),
    systemStrip: flag(raw.systemStrip, base.systemStrip),
    disabledSources: Array.isArray(raw.disabledSources) ? known.filter((id) => (raw.disabledSources as unknown[]).includes(id)) : base.disabledSources,
  };
}

/** Sessions of the sources that are switched on. */
export function enabledSessions<T extends { agent: string }>(sessions: T[], settings: Pick<Settings, 'disabledSources'>): T[] {
  return settings.disabledSources.length ? sessions.filter((session) => !settings.disabledSources.includes(session.agent)) : sessions;
}

let current: Settings = DEFAULT_SETTINGS;
let loaded = false;
const listeners = new Set<() => void>();

export function getSettings(): Settings {
  if (!loaded && typeof window !== 'undefined') {
    loaded = true;
    try {
      current = sanitize(JSON.parse(readStored(localStorage, STORAGE_KEY, LEGACY_STORAGE_KEY) ?? '{}'));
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

export function resetSettings(): void {
  updateSettings(DEFAULT_SETTINGS);
}

export function subscribeSettings(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
