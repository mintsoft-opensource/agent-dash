import { MAX_EVENTS, diffSessions, type SessionEvent } from './events';
import type { ExtensionUse } from './extensions';
import type { BudgetStatus, NotifyPrefs } from './notify';
import { getSettings } from './settings';
import { pushSample, type SystemSample } from './system';
import { trackTapes, type Tapes } from './tape';
import type { AppInfo, AppLinkId, CustomPrice, EndedDetail, Extension, LinkStatus, OpenTarget, PriceRow, RecentSession, SessionDetailData, Snapshot, TrashItem, WindowPrefs } from './types';
import type { ExportFormat, UsageApi, UsageOverview, UsageProgress, UsageQuery, UsageReport } from './usage';

export interface LinkState {
  status: LinkStatus;
  error: string | null;
  snapshot: Snapshot | null;
  /** Status history of the last hour per session, for the turn tape. */
  tapes: Tapes;
  events: SessionEvent[];
  /** The last ten minutes of system samples; empty while sampling is off. */
  system: SystemSample[];
  /** Unix ms until which notifications are paused; 0 when they are not. */
  pausedUntil: number;
  /** A session picked outside the page (the tray menu or a notification), with the time it was picked. */
  focus: { key: string; at: number } | null;
  /** The budgets that are set, as Rust measured them; null until it answered. */
  budget: BudgetStatus | null;
}

const initialState: LinkState = { status: 'connecting', error: null, snapshot: null, tapes: new Map(), events: [], system: [], pausedUntil: 0, focus: null, budget: null };

const STALE_CHECK_MS = 2_000;

/** Whether the refresh loop has missed several turns: the page then shows old numbers and must not call them live. */
export function isStale(at: number, now: number, intervalMs: number): boolean {
  return now - at > Math.max(10_000, intervalMs * 5);
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(command, args);
}

export class AgentLink {
  private listeners = new Set<() => void>();
  private state: LinkState = initialState;
  private unlisten: (() => void) | null = null;
  private closed = false;
  private intervalMs = 2_000;
  private watch: ReturnType<typeof setInterval> | null = null;

  constructor() {
    void this.start();
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getState = () => this.state;

  private update(patch: Partial<LinkState>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((listener) => listener());
  }

  private receive(snapshot: Snapshot) {
    const previous = this.state.snapshot;
    const fresh = diffSessions(previous?.sessions ?? null, snapshot.sessions, snapshot.at);
    this.update({
      snapshot,
      tapes: trackTapes(this.state.tapes, snapshot.sessions, snapshot.at),
      events: fresh.length ? [...fresh.reverse(), ...this.state.events].slice(0, MAX_EVENTS) : this.state.events,
      status: 'online',
      error: null,
    });
  }

  private async start() {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      const stops = await Promise.all([
        listen<Snapshot>('snapshot', ({ payload }) => this.receive(payload)),
        listen<SystemSample | null>('system', ({ payload }) => this.update({ system: payload ? pushSample(this.state.system, payload) : [] })),
        listen<number>('notifications-paused', ({ payload }) => this.update({ pausedUntil: payload })),
        listen<string>('select-session', ({ payload }) => this.update({ focus: { key: payload, at: Date.now() } })),
        // Rust sent desktop notifications; the tone is the page's own.
        listen<number>('notified', () => {
          if (getSettings().chime) playChime();
        }),
        listen<BudgetStatus>('budget', ({ payload }) => this.update({ budget: payload })),
      ]);
      this.watch = setInterval(() => {
        const { snapshot, status } = this.state;
        if (status === 'online' && snapshot && isStale(snapshot.at, Date.now(), this.intervalMs)) this.update({ status: 'stale' });
      }, STALE_CHECK_MS);
      if (this.closed) clearInterval(this.watch);
      const unlisten = () => stops.forEach((stop) => stop());
      if (this.closed) unlisten();
      else this.unlisten = unlisten;
      void this.info().then((info) => this.update({ pausedUntil: info.pausedUntil }), () => {});
      void this.budgetStatus().then((budget) => this.update({ budget }), () => {});
    } catch (error) {
      this.update({ status: 'offline', error: String(error) });
    }
  }

  setInterval = (ms: number) => {
    this.intervalMs = ms;
    return call<number>('set_interval', { ms });
  };
  /** Turns the system and process sampling on the refresh loop on or off. */
  setSystemSampling = (enabled: boolean) => call<void>('set_system_sampling', { enabled });
  /** Scales the whole page (the font size setting); Rust checks the range. */
  setZoom = (scale: number) => call<number>('set_zoom', { scale });
  /** Stats, subagents and the latest timeline events of one running session, by its key. */
  detail = (key: string) => call<SessionDetailData>('session_detail', { key });
  open = (key: string, target: OpenTarget) => call<void>('open_in', { key, target });
  extensions = () => call<Extension[]>('list_extensions');
  removeExtension = (id: string) => call<TrashItem>('remove_extension', { id });
  trash = () => call<TrashItem[]>('list_trash');
  restoreExtension = (id: string) => call<void>('restore_extension', { id });
  /** Ended sessions from the prompt history; the query is matched in Rust. */
  recent = (query: string) => call<RecentSession[]>('recent_sessions', { query });
  openRecent = (key: string) => call<void>('open_recent', { key });
  /** Stats, subagents and timeline of an ended session, read once from its file; the key is looked up in Rust. */
  recentDetail = (key: string) => call<EndedDetail>('recent_detail', { key });
  /** Hands the notification and budget settings to Rust, which decides notifications on its refresh loop. */
  setNotifyPrefs = (prefs: NotifyPrefs) => call<NotifyPrefs>('set_notify_prefs', { prefs });
  budgetStatus = () => call<BudgetStatus>('budget_status');
  /** Skill and subagent calls of the last 30 days, from the usage index. */
  toolUses = () => call<ExtensionUse[]>('usage_tool_uses');

  /** Version, folders and the preferences that Rust keeps. */
  info = () => call<AppInfo>('app_info');
  setPrefs = (prefs: Partial<Pick<WindowPrefs, 'startMinimized' | 'closeToTray' | 'alwaysOnTop'>>) => call<WindowPrefs>('set_prefs', prefs);
  setAutostart = (enabled: boolean) => call<boolean>('set_autostart', { enabled });
  /** Switches reading one agent CLI on or off; Rust checks the id and returns the new preferences. */
  setAgentEnabled = (id: string, enabled: boolean) => call<WindowPrefs>('set_agent_enabled', { id, enabled });
  /** Rust opens the folder picker and checks the folder; null when it was cancelled. */
  chooseConfigDir = () => call<string | null>('choose_config_dir');
  resetConfigDir = () => call<string | null>('reset_config_dir');
  openTrash = () => call<void>('open_trash');
  prices = () => call<PriceRow[]>('prices');
  /** Sets one line of the price list, or takes the user's price back (null); Rust checks it and returns the new list. */
  setPrice = (model: string, price: CustomPrice | null) => call<PriceRow[]>('set_price', { model, price });
  resetPrices = () => call<PriceRow[]>('reset_prices');
  /** Models with recorded tokens but no price, most tokens first. */
  unpricedModels = () => call<string[]>('usage_unpriced_models');
  /** Opens one of the app's own web pages in the browser; the address is fixed in Rust. */
  openLink = (link: AppLinkId) => call<void>('open_app_link', { link });
  /** Pauses notifications for some minutes; 0 resumes them. */
  pauseNotifications = (minutes: number) => call<number>('pause_notifications', { minutes });
  /** Throws the usage index away and reads every transcript again in the background. */
  rebuildUsage = () => call<void>('usage_rebuild');

  readonly usage: UsageApi = {
    progress: () => call<UsageProgress>('usage_progress'),
    overview: () => call<UsageOverview>('usage_overview'),
    report: (query: UsageQuery) => call<UsageReport>('usage_report', { query }),
    exportText: (query: UsageQuery, format: ExportFormat) => call<string>('usage_export', { query, format }),
    exportSave: (query: UsageQuery, format: ExportFormat) => call<boolean>('usage_export_save', { query, format }),
    refresh: () => call<void>('usage_refresh'),
  };

  close() {
    this.closed = true;
    this.unlisten?.();
    if (this.watch) clearInterval(this.watch);
  }
}

/** Two short notes from the page itself. The system's own notification sound is the operating system's setting. */
export function playChime(): void {
  try {
    const audio = new AudioContext();
    const gain = audio.createGain();
    gain.connect(audio.destination);
    gain.gain.setValueAtTime(0.0001, audio.currentTime);
    [880, 1320].forEach((frequency, index) => {
      const start = audio.currentTime + index * 0.13;
      const tone = audio.createOscillator();
      tone.type = 'sine';
      tone.frequency.value = frequency;
      tone.connect(gain);
      gain.gain.exponentialRampToValueAtTime(0.12, start + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.12);
      tone.start(start);
      tone.stop(start + 0.13);
    });
    setTimeout(() => void audio.close().catch(() => {}), 600);
  } catch {}
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand('copy');
    area.remove();
    return ok;
  }
}
