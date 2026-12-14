import { AGENTS, agentLabel } from './agents';
import type { Extension, ExtensionKind, ExtensionScope } from './types';

export type KindFilter = ExtensionKind | 'all';
export type ScopeFilter = ExtensionScope | 'all';
export type ExtensionSort = 'name' | 'uses' | 'lastUsed';

/** How often a skill or subagent type was used in the last 30 days: called by the model, or typed as a slash command. `name` is bare ("deploy") or plugin-qualified ("plugin:deploy"). */
export interface ExtensionUse {
  kind: ExtensionKind;
  name: string;
  count: number;
  /** How many of `count` the user typed as a slash command. */
  typed: number;
  lastUsed: number;
}

export interface UsageSummary {
  count: number;
  typed: number;
  lastUsed: number;
}

/** Usage per extension id; an id without an entry was not used. */
export type UsageMap = Map<string, UsageSummary>;

export interface ExtensionGroup {
  key: string;
  scope: ExtensionScope;
  label: string;
  /** Plugin owner (`name@marketplace`) for plugin groups, otherwise null. */
  plugin: string | null;
  items: Extension[];
  uses: number;
  lastUsed: number;
}

export type VisibleRow = { type: 'group'; key: string } | { type: 'item'; id: string };

/** The tools that load an item; the tool it was found under when Rust sent no list. */
export function usedBy(item: Pick<Extension, 'agent' | 'usedBy'>): string[] {
  return item.usedBy.length ? item.usedBy : [item.agent];
}

/** `agent` null keeps the items of every tool; otherwise only the items that tool loads. */
export function filterExtensions(items: Extension[], text: string, kind: KindFilter, scope: ScopeFilter, unusedIn: UsageMap | null = null, agent: string | null = null): Extension[] {
  const needle = text.trim().toLowerCase();
  return items.filter(
    (item) =>
      (kind === 'all' || item.kind === kind) &&
      (scope === 'all' || item.scope === scope) &&
      (agent === null || usedBy(item).includes(agent)) &&
      (!unusedIn || !unusedIn.has(item.id)) &&
      (!needle || [item.name, item.description, item.owner, ...usedBy(item).map(agentLabel)].some((value) => value?.toLowerCase().includes(needle))),
  );
}

/** Every tool that loads at least one item, with how many it loads: known tools in the app's order, then the rest by id. */
export function extensionAgents(items: Pick<Extension, 'agent' | 'usedBy'>[]): { id: string; count: number }[] {
  const found = new Map<string, number>();
  for (const item of items) for (const id of new Set(usedBy(item))) found.set(id, (found.get(id) ?? 0) + 1);
  const rank = (id: string) => {
    const index = AGENTS.findIndex((agent) => agent.id === id);
    return index < 0 ? AGENTS.length : index;
  };
  return [...found].map(([id, count]) => ({ id, count })).sort((a, b) => rank(a.id) - rank(b.id) || a.id.localeCompare(b.id));
}

/** Why an item has no delete action because another tool owns it; null when it can be deleted or is a plugin item. */
export function ownerNote(item: Pick<Extension, 'agent' | 'kind' | 'removable' | 'scope'>): string | null {
  if (item.removable || item.scope === 'plugin' || item.agent === 'claude') return null;
  return `${agentLabel(item.agent)} owns this ${item.kind}; remove it with ${agentLabel(item.agent)}. Only Claude Code items can be deleted here.`;
}

export function scopeLabel(item: Pick<Extension, 'scope' | 'owner'>): string {
  if (item.scope === 'user') return 'user';
  if (item.scope === 'project') return `project · ${item.owner}`;
  return `plugin · ${pluginName(item.owner)}`;
}

export function pluginName(owner: string): string {
  return owner.split('@')[0];
}

export function uninstallHint(owner: string): string {
  return `claude plugin uninstall ${owner}`;
}

export function counts(items: Extension[]): Record<ExtensionKind, number> {
  return { skill: items.filter((item) => item.kind === 'skill').length, agent: items.filter((item) => item.kind === 'agent').length };
}

/** Uses of one extension: matched by kind and by bare name, or by `plugin:name` for plugin entries. Several matches are added up. */
export function usageOf(item: Pick<Extension, 'kind' | 'name' | 'scope' | 'owner'>, uses: ExtensionUse[]): UsageSummary | null {
  const qualified = item.scope === 'plugin' ? `${pluginName(item.owner)}:${item.name}` : null;
  let found: UsageSummary | null = null;
  for (const use of uses) {
    if (use.kind !== item.kind || (use.name !== item.name && use.name !== qualified)) continue;
    found = found
      ? { count: found.count + use.count, typed: found.typed + use.typed, lastUsed: Math.max(found.lastUsed, use.lastUsed) }
      : { count: use.count, typed: use.typed, lastUsed: use.lastUsed };
  }
  return found && found.count > 0 ? found : null;
}

/** "3 uses: 2 by the model, 1 typed by you". */
export function usesText({ count, typed }: Pick<UsageSummary, 'count' | 'typed'>): string {
  const total = `${count} use${count === 1 ? '' : 's'}`;
  if (typed === 0) return `${total} by the model`;
  return typed === count ? `${total} typed by you` : `${total}: ${count - typed} by the model, ${typed} typed by you`;
}

export function usageMap(items: Extension[], uses: ExtensionUse[]): UsageMap {
  const map: UsageMap = new Map();
  for (const item of items) {
    const found = usageOf(item, uses);
    if (found) map.set(item.id, found);
  }
  return map;
}

export function sortExtensions(items: Extension[], sort: ExtensionSort, usage: UsageMap | null): Extension[] {
  const byName = (a: Extension, b: Extension) => a.name.localeCompare(b.name) || a.kind.localeCompare(b.kind) || a.id.localeCompare(b.id);
  const value = (item: Extension) => {
    const found = usage?.get(item.id);
    if (!found) return -1;
    return sort === 'uses' ? found.count : found.lastUsed;
  };
  return [...items].sort((a, b) => (sort === 'name' ? 0 : value(b) - value(a)) || byName(a, b));
}

/** User entries first, then one group per project, then one per plugin. Item order inside a group is kept. */
export function groupExtensions(items: Extension[], usage: UsageMap | null, sort: ExtensionSort = 'name'): ExtensionGroup[] {
  const groups = new Map<string, ExtensionGroup>();
  for (const item of items) {
    const key = `${item.scope}:${item.scope === 'user' ? '' : item.owner}`;
    let group = groups.get(key);
    if (!group) {
      const label = item.scope === 'user' ? 'User' : item.scope === 'project' ? item.owner : pluginName(item.owner);
      group = { key, scope: item.scope, label, plugin: item.scope === 'plugin' ? item.owner : null, items: [], uses: 0, lastUsed: 0 };
      groups.set(key, group);
    }
    group.items.push(item);
    const found = usage?.get(item.id);
    if (found) {
      group.uses += found.count;
      group.lastUsed = Math.max(group.lastUsed, found.lastUsed);
    }
  }
  const rank: Record<ExtensionScope, number> = { user: 0, project: 1, plugin: 2 };
  const metric = (group: ExtensionGroup) => (sort === 'uses' ? group.uses : sort === 'lastUsed' ? group.lastUsed : 0);
  return [...groups.values()].sort(
    (a, b) => rank[a.scope] - rank[b.scope] || (a.scope === 'plugin' ? metric(b) - metric(a) : 0) || a.label.localeCompare(b.label) || a.key.localeCompare(b.key),
  );
}

/** Plugin groups start collapsed once there are more than `limit` of them. */
export function collapsedByDefault(group: Pick<ExtensionGroup, 'scope'>, pluginGroups: number, limit = 3): boolean {
  return group.scope === 'plugin' && pluginGroups > limit;
}

/** Rows the keyboard can move over: every group header, plus the items of groups that are open. */
export function visibleRows(groups: ExtensionGroup[], isCollapsed: (group: ExtensionGroup) => boolean): VisibleRow[] {
  const rows: VisibleRow[] = [];
  for (const group of groups) {
    rows.push({ type: 'group', key: group.key });
    if (!isCollapsed(group)) for (const item of group.items) rows.push({ type: 'item', id: item.id });
  }
  return rows;
}

export function rowKey(row: VisibleRow): string {
  return row.type === 'group' ? `g:${row.key}` : `i:${row.id}`;
}

/** Moves a selection by `delta` rows, clamped; with nothing selected it starts at the first or last row. */
export function moveSelection(rows: VisibleRow[], selected: string | null, delta: number): string | null {
  if (rows.length === 0) return null;
  const index = selected === null ? -1 : rows.findIndex((row) => rowKey(row) === selected);
  const next = index < 0 ? (delta > 0 ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, index + delta));
  return rowKey(rows[next]);
}

/** "3d ago" style text for a unix-millis time; "—" when never used. */
export function lastUsedText(lastUsed: number | null | undefined, now: number): string {
  if (!lastUsed || lastUsed <= 0) return '—';
  const seconds = Math.max(0, (now - lastUsed) / 1000);
  if (seconds < 60) return 'just now';
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h ago`;
  return `${Math.floor(seconds / 86_400)}d ago`;
}
