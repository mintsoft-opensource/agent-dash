import type { AgentBudget } from './notify';
import { readStored } from './storage';

export type Theme = 'phosphor' | 'amber' | 'matrix';
/** The shape of the interface: corners, type and how surfaces are set apart. Colours stay with `Theme` and `Accent`. */
export type Style = 'classic' | 'terminal' | 'soft';
export type Appearance = 'system' | 'light' | 'dark';
export type Density = 'comfortable' | 'compact';
/** `theme` keeps the theme's own selection colour. The presets stay away from the status colours. */
export type Accent = 'theme' | 'cyan' | 'magenta' | 'silver';
export type Language = 'en';

export interface Settings {
  intervalMs: number;
  style: Style;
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
  /** Notify when a working session wrote nothing for `quietMinutes`. */
  notifyQuiet: boolean;
  /** Notify when a plan limit a CLI reports reaches the budget's warning level or is used up. */
  notifyLimit: boolean;
  /** Minutes without activity after which a working session counts as quiet. */
  quietMinutes: number;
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
  /** Budgets for one agent CLI, by agent id. */
  agentBudgets: Record<string, AgentBudget>;
  /** Sample CPU, memory, disks, network and the agents' processes on every refresh. */
  systemSampling: boolean;
  /** Show the CPU, memory and network strip on the Sessions tab. */
  systemStrip: boolean;
}

export const STYLES: Style[] = ['classic', 'terminal', 'soft'];
export const STYLE_INFO: Record<Style, { label: string; hint: string }> = {
  classic: { label: 'Classic', hint: 'Layered panels with thin borders' },
  terminal: { label: 'Terminal', hint: 'Square frames, all monospace' },
  soft: { label: 'Soft', hint: 'Rounded surfaces, system font' },
};
export const THEMES: Theme[] = ['phosphor', 'amber', 'matrix'];
export const APPEARANCES: Appearance[] = ['system', 'light', 'dark'];
export const DENSITIES: Density[] = ['comfortable', 'compact'];
export const ACCENTS: Accent[] = ['theme', 'cyan', 'magenta', 'silver'];
export const LANGUAGES: Language[] = ['en'];
export const INTERVALS = [1000, 2000, 5000, 10000];
export const FONT_SCALES = [0.9, 1, 1.1, 1.25];
export const MIN_BUSY_SECONDS = [10, 30, 60, 120, 300];
export const QUIET_MINUTES = [2, 5, 10, 20];
export const ERROR_STREAKS = [3, 5, 10];
export const BUDGET_WARN_PERCENTS = [50, 75, 90];
export const MAX_MONEY = 1_000_000;

const STORAGE_KEY = 'agent-dash.settings';
const LEGACY_STORAGE_KEY = 'agent-gui.settings';
const REVISION_KEY = 'agent-dash.settings-revision';
/** Goes up when a default changes in a way that settings saved earlier should follow once. */
export const SETTINGS_REVISION = 2;
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

export const DEFAULT_SETTINGS: Settings = {
  intervalMs: 2000,
  style: 'classic',
  theme: 'phosphor',
  appearance: 'system',
  scanlines: false,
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
  notifyQuiet: true,
  notifyLimit: true,
  quietMinutes: 5,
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
  agentBudgets: {},
  systemSampling: true,
  systemStrip: true,
};

/** An amount of money as typed by a person: a finite number from 0 to `MAX_MONEY`, in whole cents. */
export function money(value: unknown, fallback: number): number {
  const amount = typeof value === 'string' && value.trim() !== '' ? Number(value) : value;
  if (typeof amount !== 'number' || !Number.isFinite(amount) || amount < 0) return fallback;
  return Math.min(MAX_MONEY, Math.round(amount * 100) / 100);
}

const AGENT_ID = /^[a-z][a-z0-9_-]{0,31}$/;

/** The budgets of single agents: amounts as `money` takes them; an agent with neither budget is left out. */
export function agentBudgets(input: unknown): Record<string, AgentBudget> {
  const budgets: Record<string, AgentBudget> = {};
  if (!input || typeof input !== 'object' || Array.isArray(input)) return budgets;
  for (const [agent, value] of Object.entries(input as Record<string, unknown>)) {
    if (!AGENT_ID.test(agent) || !value || typeof value !== 'object') continue;
    const raw = value as Partial<Record<keyof AgentBudget, unknown>>;
    const budget = { daily: money(raw.daily, 0), monthly: money(raw.monthly, 0) };
    if (budget.daily > 0 || budget.monthly > 0) budgets[agent] = budget;
  }
  return budgets;
}

export function sanitize(input: unknown): Settings {
  const raw = (input && typeof input === 'object' ? input : {}) as Partial<Record<keyof Settings, unknown>>;
  const base = DEFAULT_SETTINGS;
  const flag = (value: unknown, fallback: boolean) => (typeof value === 'boolean' ? value : fallback);
  const pick = <T>(value: unknown, allowed: readonly T[], fallback: T): T => (allowed.includes(value as T) ? (value as T) : fallback);
  const time = (value: unknown, fallback: string) => (typeof value === 'string' && TIME.test(value) ? value : fallback);
  return {
    intervalMs: pick(raw.intervalMs, INTERVALS, base.intervalMs),
    style: pick(raw.style, STYLES, base.style),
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
    notifyQuiet: flag(raw.notifyQuiet, base.notifyQuiet),
    notifyLimit: flag(raw.notifyLimit, base.notifyLimit),
    quietMinutes: pick(raw.quietMinutes, QUIET_MINUTES, base.quietMinutes),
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
    agentBudgets: agentBudgets(raw.agentBudgets),
    systemSampling: flag(raw.systemSampling, base.systemSampling),
    systemStrip: flag(raw.systemStrip, base.systemStrip),
  };
}

/**
 * Settings are saved whole, so those saved before revision 2 carry the old default "scanlines on" whether or not
 * anybody chose it. They follow the new default once; scanlines switched on after that stay on.
 */
export function migrate(stored: unknown, revision: number): unknown {
  if (revision >= 2 || !stored || typeof stored !== 'object') return stored;
  return { ...stored, scanlines: false };
}

let current: Settings = DEFAULT_SETTINGS;
let loaded = false;
const listeners = new Set<() => void>();

export function getSettings(): Settings {
  if (!loaded && typeof window !== 'undefined') {
    loaded = true;
    try {
      const revision = Number(localStorage.getItem(REVISION_KEY)) || 1;
      current = sanitize(migrate(JSON.parse(readStored(localStorage, STORAGE_KEY, LEGACY_STORAGE_KEY) ?? '{}'), revision));
      if (revision < SETTINGS_REVISION) {
        localStorage.setItem(REVISION_KEY, String(SETTINGS_REVISION));
        localStorage.setItem(STORAGE_KEY, JSON.stringify(current));
      }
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
