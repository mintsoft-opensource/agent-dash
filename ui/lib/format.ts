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

export function clockTime(unixMillis: number | null): string {
  if (!unixMillis) return '—';
  const date = new Date(unixMillis);
  const sameDay = date.toDateString() === new Date().toDateString();
  return sameDay ? date.toTimeString().slice(0, 8) : `${date.toISOString().slice(0, 10)} ${date.toTimeString().slice(0, 5)}`;
}

export function shortModel(model: string | null): string {
  if (!model) return '—';
  return model.replace(/^claude-/, '').replace(/-(\d{8})$/, '');
}

export function shortPath(path: string): string {
  const unix = /^\/(?:Users|home)\/[^/]+/.exec(path);
  if (unix) return `~${path.slice(unix[0].length)}`;
  const windows = /^[A-Za-z]:\\Users\\[^\\]+/i.exec(path);
  if (windows) return `~${path.slice(windows[0].length)}`;
  return path;
}

export function resumeCommand(sessionId: string): string {
  return `claude --resume ${sessionId}`;
}
