import { duration, localDay, tokens, usd } from './format';

export { localDay };
import type { Usage } from './types';

export interface Totals { usage: Usage; cost: number | null; costPartial: boolean; messages: number }
export interface Block { start: number; end: number; lastAt: number; usage: Usage; cost: number | null; costPartial: boolean; burnPerHour: number | null; projected: number | null } // unix ms
/** The current 5-hour block of one agent CLI. */
export interface AgentBlock extends Block { agent: string }
/** `blocks`: most expensive first; `burnPerHour`: all of them together. */
export interface UsageOverview { today: Totals; week: Totals; month: Totals; calendarMonth: Totals; blocks: AgentBlock[]; burnPerHour: number | null; firstAt: number | null; files: number; messages: number; agents: AgentSpend[] } // week = last 7 local days, month = last 30
/** Today and month to date of one agent CLI, most expensive first. */
export interface AgentSpend { agent: string; today: Totals; calendarMonth: Totals }
/** The days just before a report's range, as many as it has, with the same filters. A change is a share: 0.12 = 12% more; null = nothing to compare with. */
export interface Comparison { from: string; to: string; total: Totals; costChange: number | null; tokenChange: number | null }
export type GroupBy = 'day' | 'week' | 'month';
export interface UsageQuery extends UsageFilters { from: string; to: string; group: GroupBy } // local days "YYYY-MM-DD", inclusive
/** What a report is narrowed to: an agent id, a project cwd or a model id, as the breakdown tables name them. */
export type FilterKind = 'agent' | 'project' | 'model';
export type UsageFilters = Partial<Record<FilterKind, string>>;
export const FILTER_KINDS: FilterKind[] = ['agent', 'project', 'model'];
export interface Period { label: string; start: string; end: string; usage: Usage; cost: number | null; costPartial: boolean; messages: number }
export interface Group { name: string; usage: Usage; cost: number | null; costPartial: boolean; messages: number; lastAt: number | null }
export interface SessionUse { agent: string; sessionId: string; resumeCommand: string | null; project: string; usage: Usage; cost: number | null; costPartial: boolean; messages: number; firstAt: number; lastAt: number }
export interface UsageReport { from: string; to: string; group: GroupBy; total: Totals; series: Period[]; projects: Group[]; models: Group[]; sources: Group[] /* name = provider id */; sessions: SessionUse[] /* the most expensive, cut */; sessionCount: number /* before the cut */; heatmap: { cost: number[][]; tokens: number[][] }; previous: Comparison } // heatmap[weekday 0=Mon][hour 0-23]
export interface UsageProgress { running: boolean; filesDone: number; filesTotal: number; bytesDone: number; bytesTotal: number; indexedFiles: number; cacheBytes: number; updatedAt: number | null; error: string | null }
export type ExportFormat = 'csv' | 'json';
export interface UsageApi {
  progress(): Promise<UsageProgress>;
  overview(): Promise<UsageOverview>;
  report(query: UsageQuery): Promise<UsageReport>;
  exportText(query: UsageQuery, format: ExportFormat): Promise<string>; // for "copy"
  exportSave(query: UsageQuery, format: ExportFormat): Promise<boolean>; // Rust opens the OS save dialog and writes the file; false = cancelled
  refresh(): Promise<void>; // ask the background indexer for a pass now
}

export type Preset = 'today' | '7d' | '30d' | 'custom';
/** What the chart, the heatmap and the share bars measure. */
export type Metric = 'cost' | 'fresh' | 'all';

export const PRESETS: { id: Preset; label: string }[] = [
  { id: 'today', label: 'Today' },
  { id: '7d', label: '7 days' },
  { id: '30d', label: '30 days' },
  { id: 'custom', label: 'Custom' },
];
export const METRICS: { id: Metric; label: string }[] = [
  { id: 'cost', label: 'Est. cost' },
  { id: 'fresh', label: 'Fresh tokens' },
  { id: 'all', label: 'All tokens' },
];
export const WEEKDAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
export const ESTIMATE_NOTE = 'Estimate at API prices; subscription plans are billed differently';

const DAY = /^(\d{4})-(\d{2})-(\d{2})$/;
const pad = (value: number) => String(value).padStart(2, '0');

/** A local day as a Date at local midnight, or null when the text is not a real day. */
export function parseDay(day: string): Date | null {
  const match = DAY.exec(day);
  if (!match) return null;
  const [year, month, date] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const value = new Date(year, month - 1, date);
  return value.getFullYear() === year && value.getMonth() === month - 1 && value.getDate() === date ? value : null;
}

export function addDays(day: string, count: number): string {
  const date = parseDay(day);
  if (!date) return day;
  date.setDate(date.getDate() + count);
  return localDay(date);
}

/** Number of days in an inclusive range; 0 when it is invalid or reversed. */
export function rangeDays(from: string, to: string): number {
  const start = parseDay(from);
  const end = parseDay(to);
  if (!start || !end) return 0;
  // Date.UTC keeps daylight-saving days from counting as 23 or 25 hours.
  const days = Math.round((Date.UTC(end.getFullYear(), end.getMonth(), end.getDate()) - Date.UTC(start.getFullYear(), start.getMonth(), start.getDate())) / 86_400_000);
  return days >= 0 ? days + 1 : 0;
}

/** The range a fixed preset covers, ending today. */
export function presetRange(preset: Exclude<Preset, 'custom'>, today: Date): { from: string; to: string } {
  const to = localDay(today);
  const back = preset === 'today' ? 0 : preset === '7d' ? 6 : 29;
  return { from: addDays(to, -back), to };
}

/** Why a custom range cannot be used, or null when it is fine. */
export function validateRange(from: string, to: string, today: Date): string | null {
  if (!parseDay(from) || !parseDay(to)) return 'Pick both dates';
  if (from > to) return 'Start date is after end date';
  if (to > localDay(today)) return 'End date is in the future';
  return null;
}

/** Groupings that make sense for a range: weeks from 14 days, months from 60. */
export function allowedGroups(from: string, to: string): GroupBy[] {
  const days = rangeDays(from, to);
  const groups: GroupBy[] = ['day'];
  if (days >= 14) groups.push('week');
  if (days >= 60) groups.push('month');
  return groups;
}

export function buildQuery(from: string, to: string, group: GroupBy): UsageQuery {
  return { from, to, group: allowedGroups(from, to).includes(group) ? group : 'day' };
}

export function freshTokens(usage: Usage): number {
  return usage.input + usage.output;
}

export function cacheTokens(usage: Usage): number {
  return usage.cacheRead + usage.cacheWrite5m + usage.cacheWrite1h;
}

/** Share of the cache-eligible input that was served from cache, 0 to 1; null without input. */
export function cacheHitRatio(usage: Usage): number | null {
  const base = usage.cacheRead + usage.input + usage.cacheWrite5m + usage.cacheWrite1h;
  return base > 0 ? usage.cacheRead / base : null;
}

/** Percentages (0 to 100) of each value in the total; all zero when the total is zero. */
export function shares(values: number[]): number[] {
  const total = values.reduce((sum, value) => sum + Math.max(0, value), 0);
  return values.map((value) => (total > 0 ? (Math.max(0, value) / total) * 100 : 0));
}

export function metricValue(item: { usage: Usage; cost: number | null }, metric: Metric): number {
  if (metric === 'cost') return item.cost ?? 0;
  return metric === 'fresh' ? freshTokens(item.usage) : freshTokens(item.usage) + cacheTokens(item.usage);
}

export function formatMetric(value: number, metric: Metric, partial = false): string {
  return metric === 'cost' ? usd(value, partial) : tokens(value);
}

export type StackPart = 'cost' | 'fresh' | 'cache';

/** The bar chart parts for a series, drawn bottom first. Tokens stack fresh under cache only for ALL TOKENS. */
export function seriesStacks(series: Period[], metric: Metric): { part: StackPart; values: number[] }[] {
  if (metric === 'cost') return [{ part: 'cost', values: series.map((period) => period.cost ?? 0) }];
  const fresh = { part: 'fresh' as const, values: series.map((period) => freshTokens(period.usage)) };
  return metric === 'fresh' ? [fresh] : [fresh, { part: 'cache', values: series.map((period) => cacheTokens(period.usage)) }];
}

/** Sentence for the chart's aria-label naming the busiest period. */
export function seriesPeak(series: Period[], metric: Metric): string {
  let best = -1;
  let top = 0;
  for (const [index, period] of series.entries()) {
    const value = metricValue(period, metric);
    if (value > top) [best, top] = [index, value];
  }
  if (best < 0) return 'No usage in this range';
  const period = series[best];
  return `Peak ${period.label}: ${formatMetric(metricValue(period, metric), metric, metric === 'cost' && period.costPartial)}`;
}

/** First, middle and last labels of a series for the axis under a chart. */
export function seriesAxis(series: Period[]): string[] {
  if (series.length === 0) return [];
  if (series.length <= 2) return series.map((period) => period.label);
  return [series[0].label, series[Math.floor((series.length - 1) / 2)].label, series[series.length - 1].label];
}

/** Groups sorted by the metric, largest first, with each one's share of the total. */
export function rankGroups<T extends { usage: Usage; cost: number | null }>(groups: T[], metric: Metric): { item: T; share: number }[] {
  const sorted = [...groups].sort((a, b) => metricValue(b, metric) - metricValue(a, metric));
  const percent = shares(sorted.map((group) => metricValue(group, metric)));
  return sorted.map((item, index) => ({ item, share: percent[index] }));
}

/** Most expensive sessions first; sessions without a price sort by tokens after priced ones. */
/** Narrows to `name`, or drops the filter when it already holds `name`. */
export function toggleFilter(filters: UsageFilters, kind: FilterKind, name: string): UsageFilters {
  const next = { ...filters };
  if (next[kind] === name) delete next[kind];
  else next[kind] = name;
  return next;
}

/** The filters that are set, in table order. */
export function activeFilters(filters: UsageFilters): { kind: FilterKind; name: string }[] {
  return FILTER_KINDS.flatMap((kind) => {
    const name = filters[kind];
    return name ? [{ kind, name }] : [];
  });
}

export function topSessions(sessions: SessionUse[], limit: number): SessionUse[] {
  return [...sessions]
    .sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || metricValue(b, 'all') - metricValue(a, 'all'))
    .slice(0, limit);
}

/** Last segment of a folder path, either separator. */
export function folderName(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** `[folder, parent]` of a project path, so a narrow column can lead with the part that tells rows apart. */
export function splitProject(path: string): [string, string] {
  const trimmed = path.replace(/[\\/]+$/, '');
  const cut = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  if (cut < 0) return [trimmed || path, ''];
  const folder = trimmed.slice(cut + 1);
  return folder ? [folder, trimmed.slice(0, cut)] : [trimmed, ''];
}

export function shortId(id: string): string {
  return id.slice(0, 8);
}

/** Local "HH:MM" of a unix-ms time. */
export function hourMinute(unixMillis: number): string {
  const date = new Date(unixMillis);
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export interface BlockState {
  active: boolean;
  /** Elapsed share of the block, 0 to 1. */
  fraction: number;
  range: string;
  elapsed: string;
  left: string;
}

/** Where `now` sits in a 5-hour block; inactive when there is none or it has ended. */
export function blockState(block: Block | null, now: number): BlockState {
  if (!block || now >= block.end || block.end <= block.start) return { active: false, fraction: 0, range: '—', elapsed: '—', left: '—' };
  const span = block.end - block.start;
  const done = Math.max(0, Math.min(span, now - block.start));
  return {
    active: true,
    fraction: done / span,
    range: `${hourMinute(block.start)}–${hourMinute(block.end)}`,
    elapsed: duration(done / 1000),
    left: duration((span - done) / 1000),
  };
}

/** Byte size as "340 MB" or "1.2 GB" (decimal units, like file managers). */
export function bytesLabel(bytes: number): string {
  const value = Math.max(0, bytes);
  if (value >= 1e9) return `${(value / 1e9).toFixed(1)} GB`;
  if (value >= 1e6) return `${Math.round(value / 1e6)} MB`;
  if (value >= 1e3) return `${Math.round(value / 1e3)} KB`;
  return `${Math.round(value)} B`;
}

/** "1.2 / 4.8 GB": both sides in the unit of the total. */
export function bytesOf(done: number, total: number): string {
  const unit = total >= 1e9 ? { size: 1e9, name: 'GB', digits: 1 } : total >= 1e6 ? { size: 1e6, name: 'MB', digits: 0 } : { size: 1e3, name: 'KB', digits: 0 };
  return `${(Math.max(0, done) / unit.size).toFixed(unit.digits)} / ${(Math.max(0, total) / unit.size).toFixed(unit.digits)} ${unit.name}`;
}

/** Indexing progress, 0 to 1, by bytes when known and by files otherwise. */
export function progressFraction(progress: UsageProgress): number {
  if (progress.bytesTotal > 0) return Math.min(1, progress.bytesDone / progress.bytesTotal);
  return progress.filesTotal > 0 ? Math.min(1, progress.filesDone / progress.filesTotal) : 0;
}

export function progressLabel(progress: UsageProgress): string {
  return `INDEXING ${progress.filesDone} / ${progress.filesTotal} files · ${bytesOf(progress.bytesDone, progress.bytesTotal)}`;
}

/** How long to wait before the next progress poll. */
export function pollDelay(progress: UsageProgress | null): number {
  return progress?.running ? 1000 : 15_000;
}

/** True when an indexing pass finished between two polls, so the numbers should be reloaded. */
export function passFinished(previous: UsageProgress | null, next: UsageProgress): boolean {
  if (!previous) return false;
  return (previous.running && !next.running) || (!next.running && next.updatedAt !== previous.updatedAt);
}

/** Labels for 24 hour columns, one every 3 hours. */
export function hourLabels(): string[] {
  return Array.from({ length: 24 }, (_, hour) => (hour % 3 === 0 ? pad(hour) : ''));
}

/** Sentence naming the busiest weekday and hour of a heatmap. */
export function heatmapPeak(rows: number[][], metric: Metric): string {
  let row = -1;
  let column = -1;
  let value = 0;
  for (const [rowIndex, cells] of rows.entries()) {
    for (const [cell, amount] of cells.entries()) {
      if (amount > value) [row, column, value] = [rowIndex, cell, amount];
    }
  }
  if (row < 0) return 'No activity in this range';
  return `Busiest hour ${WEEKDAYS[row] ?? '?'} ${pad(column)}:00 · ${metric === 'cost' ? `est. ${usd(value)}` : `${tokens(value)} tokens`}`;
}

/** A change from Rust's `Comparison` as people read it: "+12%", "−5%", "0%", or "—" when there is nothing to compare with. */
export function changeText(change: number | null): string {
  if (change === null || !Number.isFinite(change)) return '—';
  const percent = Math.round(change * 100);
  if (percent === 0) return '0%';
  return percent > 0 ? `+${percent}%` : `−${-percent}%`;
}
