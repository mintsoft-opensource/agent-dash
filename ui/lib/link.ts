import { MAX_EVENTS, diffSessions, type SessionEvent } from './events';
import { trackSessions, type Trends } from './history';
import { enabledNotices, watchSessions, type Notice, type Watches } from './notify';
import { getSettings } from './settings';
import type { Extension, LinkStatus, OpenTarget, Snapshot, Subagent, TimelineEvent, TrashItem } from './types';

export interface LinkState {
  status: LinkStatus;
  error: string | null;
  snapshot: Snapshot | null;
  trends: Trends;
  events: SessionEvent[];
}

const initialState: LinkState = { status: 'connecting', error: null, snapshot: null, trends: new Map(), events: [] };

export class AgentLink {
  private listeners = new Set<() => void>();
  private state: LinkState = initialState;
  private unlisten: (() => void) | null = null;
  private closed = false;
  private watches: Watches | null = null;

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
    const watched = watchSessions(this.watches, snapshot.sessions, snapshot.at);
    this.watches = watched.watches;
    enabledNotices(watched.notices, getSettings()).forEach((notice) => void sendNotice(notice));
    this.update({
      snapshot,
      trends: trackSessions(this.state.trends, snapshot.sessions),
      events: fresh.length ? [...fresh.reverse(), ...this.state.events].slice(0, MAX_EVENTS) : this.state.events,
      status: 'online',
      error: null,
    });
  }

  private async start() {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      const unlisten = await listen<Snapshot>('snapshot', ({ payload }) => this.receive(payload));
      if (this.closed) unlisten();
      else this.unlisten = unlisten;
    } catch (error) {
      this.update({ status: 'offline', error: String(error) });
    }
  }

  async setInterval(ms: number): Promise<void> {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('set_interval', { ms });
  }

  async timeline(sessionId: string): Promise<TimelineEvent[]> {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<TimelineEvent[]>('timeline', { sessionId });
  }

  async subagents(sessionId: string): Promise<Subagent[]> {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<Subagent[]>('subagents', { sessionId });
  }

  async open(sessionId: string, target: OpenTarget): Promise<void> {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('open_in', { sessionId, target });
  }

  async extensions(): Promise<Extension[]> {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<Extension[]>('list_extensions');
  }

  async removeExtension(id: string): Promise<TrashItem> {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<TrashItem>('remove_extension', { id });
  }

  async trash(): Promise<TrashItem[]> {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<TrashItem[]>('list_trash');
  }

  async restoreExtension(id: string): Promise<void> {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('restore_extension', { id });
  }

  close() {
    this.closed = true;
    this.unlisten?.();
  }
}

async function sendNotice(notice: Notice): Promise<void> {
  try {
    const api = await import('@tauri-apps/plugin-notification');
    let granted = await api.isPermissionGranted();
    if (!granted) granted = (await api.requestPermission()) === 'granted';
    if (granted) api.sendNotification({ title: notice.title, body: notice.body });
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
