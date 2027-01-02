import type { Usage } from './types';

export function duration(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const days = Math.floor(s / 86400);
  const hours = Math.floor((s % 86400) / 3600);
  const minutes = Math.floor((s % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m ${s % 60}s`;
  return `${s}s`;
}

export function since(from: number | null, now: number): string {
  return from && from > 0 ? duration((now - from) / 1000) : '—';
}

/** "Tue 09:12", local time. */
export function dayTime(unixMillis: number): string {
  const date = new Date(unixMillis);
  return `${date.toLocaleDateString('en-US', { weekday: 'short' })} ${date.toTimeString().slice(0, 5)}`;
}

/** `text` with its first letter in upper case: labels are written in sentence case. */
export function sentence(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function tokens(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return '0';
  if (value < 1000) return String(Math.round(value));
  if (value < 1_000_000) return `${(value / 1000).toFixed(value < 10_000 ? 1 : 0)}K`;
  if (value < 1_000_000_000) return `${(value / 1_000_000).toFixed(value < 10_000_000 ? 2 : 1)}M`;
  return `${(value / 1_000_000_000).toFixed(2)}B`;
}

export function usd(value: number | null, partial = false): string {
  if (value === null || !Number.isFinite(value)) return '—';
  const digits = value < 1 ? 3 : 2;
  return `${partial ? '≥' : ''}$${value.toFixed(digits)}`;
}

export function totalTokens(usage: Usage): number {
  return usage.input + usage.output + usage.cacheRead + usage.cacheWrite5m + usage.cacheWrite1h;
}

const pad = (value: number) => String(value).padStart(2, '0');

/** The local calendar day of a date, "YYYY-MM-DD" (no UTC conversion). */
export function localDay(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function clockTime(unixMillis: number | null): string {
  if (!unixMillis) return '—';
  const date = new Date(unixMillis);
  const sameDay = date.toDateString() === new Date().toDateString();
  return sameDay ? date.toTimeString().slice(0, 8) : `${localDay(date)} ${date.toTimeString().slice(0, 5)}`;
}

/** The mark Rust puts after a model id whose long-context prices applied. */
export const LONG_TIER = '[long]';

/** A model id without `claude-`, a date suffix or the long-context mark; that mark reads " · long". */
export function shortModel(model: string | null): string {
  if (!model) return '—';
  const long = model.endsWith(LONG_TIER);
  const base = (long ? model.slice(0, -LONG_TIER.length) : model).replace(/^claude-/, '').replace(/-(\d{8})$/, '');
  return long ? `${base} · long` : base;
}

/** A price list line's model: "gpt-6-astra · over 272K input" for a long-context line. */
export function priceModel(row: { model: string; longAbove: number | null }): string {
  const base = shortModel(row.model.endsWith(LONG_TIER) ? row.model.slice(0, -LONG_TIER.length) : row.model);
  return row.longAbove === null ? base : `${base} · over ${tokens(row.longAbove)} input`;
}

/** A price in dollars per million tokens; "—" where the vendor does not bill it. */
export function priceCell(value: number | null): string {
  return value === null ? '—' : value.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 6, useGrouping: false });
}

export const NO_CACHE_WRITE = 'The vendor does not bill cache writes';

/** Why a cost reads "—". */
export const NO_COST = 'No estimate: the model has no known price, or the tool records no tokens';

/** Why the folder buttons of a session are off. */
export const NO_FOLDER = 'The tool does not record the project folder';

/** The title of a resume button: the command, or why there is none. */
export function resumeTitle(agentLabel: string, command: string | null): string {
  return command ? `Copy \`${command}\`` : `${agentLabel} has no resume command`;
}

/** `text` with the first path inside `folder` made relative to it: what the files of a session have in common says nothing. */
export function relativeTo(text: string, folder: string): string {
  const base = folder.replace(/[\\/]+$/, '');
  if (!base) return text;
  const at = text.indexOf(base);
  const separator = text[at + base.length];
  if (at < 0 || (separator !== '/' && separator !== '\\') || (at > 0 && !/[\s"'(]/.test(text[at - 1]))) return text;
  return text.slice(0, at) + text.slice(at + base.length + 1);
}

export function shortPath(path: string): string {
  const unix = /^\/(?:Users|home)\/[^/]+/.exec(path);
  if (unix) return `~${path.slice(unix[0].length)}`;
  const windows = /^[A-Za-z]:\\Users\\[^\\]+/i.exec(path);
  if (windows) return `~${path.slice(windows[0].length)}`;
  return path;
}
