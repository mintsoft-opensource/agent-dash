import type { SortKey } from './sessions';
import { readStored } from './storage';

/** What the window looked like last time: remembered between runs, separate from the user's settings. */
export type Tab = 'sessions' | 'extensions' | 'usage' | 'system';
export const TABS: Tab[] = ['sessions', 'extensions', 'usage', 'system'];
export const TAB_LABEL: Record<Tab, string> = { sessions: 'Sessions', extensions: 'Skills & agents', usage: 'Usage', system: 'System' };
export const SORT_KEYS: SortKey[] = ['started', 'status', 'activity', 'name', 'context', 'tokens', 'cost'];

/** Tabs of the session detail. The open one is remembered for the app, not per session. */
export type DetailTab = 'activity' | 'tokens' | 'cost' | 'agents' | 'tools' | 'system';
export const DETAIL_TABS: DetailTab[] = ['activity', 'tokens', 'cost', 'agents', 'tools', 'system'];
export const DETAIL_TAB_LABEL: Record<DetailTab, string> = { activity: 'Activity', tokens: 'Tokens', cost: 'Cost', agents: 'Subagents', tools: 'Tools & files', system: 'System' };

/** The detail tab `delta` steps away, wrapping around at both ends. */
export function stepDetailTab(current: DetailTab, delta: number): DetailTab {
  const count = DETAIL_TABS.length;
  return DETAIL_TABS[(((DETAIL_TABS.indexOf(current) + delta) % count) + count) % count];
}

export const LIST_MIN = 248;
export const LIST_MAX = 560;
export const LIST_DEFAULT = 320;

export interface Layout {
  tab: Tab;
  /** Width of the session list in CSS pixels. */
  listWidth: number;
  /** Session shown in the detail area; kept so the same one is selected again after a restart. */
  selected: string | null;
  sort: SortKey;
  reverse: boolean;
  /** Ids of the panels and sections the user folded away. */
  collapsed: string[];
  detailTab: DetailTab;
  /** The agent chip above the session list; null is "All". */
  agentFilter: string | null;
  /** The usage tab's range preset (a custom range is not kept), grouping and metric. */
  usagePreset: UsagePreset;
  usageGroup: UsageGroup;
  usageMetric: UsageMetric;
}

export type UsagePreset = 'today' | '7d' | '30d';
export type UsageGroup = 'day' | 'week' | 'month';
export type UsageMetric = 'cost' | 'fresh' | 'all';
const USAGE_PRESETS: UsagePreset[] = ['today', '7d', '30d'];
const USAGE_GROUPS: UsageGroup[] = ['day', 'week', 'month'];
const USAGE_METRICS: UsageMetric[] = ['cost', 'fresh', 'all'];

export const DEFAULT_LAYOUT: Layout = { tab: 'sessions', listWidth: LIST_DEFAULT, selected: null, sort: 'status', reverse: false, collapsed: ['events'], detailTab: 'activity', agentFilter: null, usagePreset: '7d', usageGroup: 'day', usageMetric: 'cost' };

export function clampListWidth(width: number): number {
  return Number.isFinite(width) ? Math.round(Math.max(LIST_MIN, Math.min(LIST_MAX, width))) : LIST_DEFAULT;
}

export function sanitizeLayout(input: unknown): Layout {
  const raw = (input && typeof input === 'object' ? input : {}) as Partial<Record<keyof Layout, unknown>>;
  return {
    tab: TABS.includes(raw.tab as Tab) ? (raw.tab as Tab) : DEFAULT_LAYOUT.tab,
    listWidth: typeof raw.listWidth === 'number' ? clampListWidth(raw.listWidth) : LIST_DEFAULT,
    selected: typeof raw.selected === 'string' && raw.selected.length <= 128 ? raw.selected : null,
    sort: SORT_KEYS.includes(raw.sort as SortKey) ? (raw.sort as SortKey) : DEFAULT_LAYOUT.sort,
    reverse: raw.reverse === true,
    collapsed: Array.isArray(raw.collapsed) ? [...new Set(raw.collapsed.filter((id): id is string => typeof id === 'string' && id.length <= 64))].slice(0, 64) : DEFAULT_LAYOUT.collapsed,
    detailTab: DETAIL_TABS.includes(raw.detailTab as DetailTab) ? (raw.detailTab as DetailTab) : DEFAULT_LAYOUT.detailTab,
    agentFilter: typeof raw.agentFilter === 'string' && /^[a-z0-9_-]{1,32}$/.test(raw.agentFilter) ? raw.agentFilter : null,
    usagePreset: USAGE_PRESETS.includes(raw.usagePreset as UsagePreset) ? (raw.usagePreset as UsagePreset) : DEFAULT_LAYOUT.usagePreset,
    usageGroup: USAGE_GROUPS.includes(raw.usageGroup as UsageGroup) ? (raw.usageGroup as UsageGroup) : DEFAULT_LAYOUT.usageGroup,
    usageMetric: USAGE_METRICS.includes(raw.usageMetric as UsageMetric) ? (raw.usageMetric as UsageMetric) : DEFAULT_LAYOUT.usageMetric,
  };
}

export function toggleCollapsed(collapsed: string[], id: string): string[] {
  return collapsed.includes(id) ? collapsed.filter((item) => item !== id) : [...collapsed, id];
}

const STORAGE_KEY = 'agent-dash.layout';
const LEGACY_STORAGE_KEY = 'agent-gui.layout';
let current: Layout = DEFAULT_LAYOUT;
let loaded = false;
const listeners = new Set<() => void>();

export function getLayout(): Layout {
  if (!loaded && typeof window !== 'undefined') {
    loaded = true;
    try {
      current = sanitizeLayout(JSON.parse(readStored(localStorage, STORAGE_KEY, LEGACY_STORAGE_KEY) ?? '{}'));
    } catch {
      current = DEFAULT_LAYOUT;
    }
  }
  return current;
}

export function getServerLayout(): Layout {
  return DEFAULT_LAYOUT;
}

export function updateLayout(patch: Partial<Layout>): void {
  current = sanitizeLayout({ ...getLayout(), ...patch });
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(current));
  } catch {}
  listeners.forEach((listener) => listener());
}

export function subscribeLayout(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
