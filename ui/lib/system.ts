export type Load = 'ok' | 'warn' | 'crit';

export interface DiskSample { name: string; mount: string; total: number; available: number; readPerSec: number | null; writePerSec: number | null } // bytes, bytes/s
export interface ProcessUse { pid: number; name: string; cpu: number; memory: number } // cpu = % of the whole machine, memory = RSS bytes
// cpu = % of the whole machine, memory = RSS bytes, both summed over the session's process tree; memoryShare = % of the machine's memory;
// processes = the tree, busiest first, kept only on the newest sample of a history
export interface AgentProcess { key: string; pid: number; cpu: number; memory: number; children: number; memoryShare: number; processes: ProcessUse[] }
export interface SystemSample {
  at: number; cpu: number; cores: number[];                       // percent 0-100
  memoryUsed: number; memoryTotal: number; swapUsed: number; swapTotal: number;
  disks: DiskSample[]; netRxPerSec: number; netTxPerSec: number;
  loadAverage: [number, number, number] | null;                    // null on Windows
  uptimeSecs: number; agents: AgentProcess[]; agentsCpu: number; agentsMemory: number; sampleMs: number;
}

/** How much history the System views keep. */
export const SYSTEM_HISTORY_MS = 10 * 60_000;

/**
 * Adds a sample and drops everything older than `windowMs` before the newest one. Samples stay sorted by time;
 * a late sample is inserted in place, one with the same time replaces the old one, and a sample far behind the
 * newest (the clock jumped back) starts a fresh history.
 */
export function pushSample(history: SystemSample[], sample: SystemSample, windowMs = SYSTEM_HISTORY_MS): SystemSample[] {
  const last = history[history.length - 1];
  if (!last || sample.at >= last.at) {
    const kept = last && sample.at === last.at ? history.slice(0, -1) : history;
    const cutoff = sample.at - windowMs;
    return [...kept.filter((item) => item.at >= cutoff).map(withoutProcesses), sample];
  }
  if (sample.at < last.at - windowMs) return [sample];
  const next = history.filter((item) => item.at !== sample.at);
  const index = next.findIndex((item) => item.at > sample.at);
  next.splice(index, 0, sample);
  return next;
}

/** Older samples are only charted, so the per-process lists stay with the newest one. */
function withoutProcesses(sample: SystemSample): SystemSample {
  if (!sample.agents.some((agent) => agent.processes.length > 0)) return sample;
  return { ...sample, agents: sample.agents.map((agent) => ({ ...agent, processes: [] })) };
}

/** A session's part of the CPU the machine is using right now, in percent; null while the machine is nearly idle. */
export function shareOfLoad(agentCpu: number, systemCpu: number): number | null {
  return systemCpu >= 1 ? Math.max(0, Math.min(100, (agentCpu / systemCpu) * 100)) : null;
}

export const LOAD_TEXT: Record<Load, string> = { ok: 'text-fg', warn: 'text-amber', crit: 'text-red' };

export function loadLevel(value: number): Load {
  if (!Number.isFinite(value)) return 'ok';
  if (value >= 95) return 'crit';
  if (value >= 80) return 'warn';
  return 'ok';
}

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];

function scaled(value: number): { amount: number; unit: number } {
  let amount = Number.isFinite(value) ? Math.max(0, value) : 0;
  let unit = 0;
  while (amount >= 1024 && unit < UNITS.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return { amount, unit };
}

function figure(amount: number, unit: number): string {
  if (unit === 0) return String(Math.round(amount));
  return amount.toFixed(amount < 100 ? 1 : 0).replace(/\.0$/, '');
}

/** Binary byte size, such as "1.2 GB". */
export function bytes(value: number): string {
  const { amount, unit } = scaled(value);
  return `${figure(amount, unit)} ${UNITS[unit]}`;
}

/** Transfer rate, such as "3.4 MB/s"; "—" when unknown. */
export function rate(value: number | null): string {
  return value === null || !Number.isFinite(value) ? '—' : `${bytes(value)}/s`;
}

/** Used and total in the unit of the total, such as "19.5/32 GB". */
export function bytesPair(used: number, total: number): string {
  const { unit } = scaled(total);
  const factor = 1024 ** unit;
  return `${figure(Math.max(0, used) / factor, unit)}/${figure(Math.max(0, total) / factor, unit)} ${UNITS[unit]}`;
}

export function percent(used: number, total: number): number {
  if (!(total > 0) || !Number.isFinite(used)) return 0;
  return Math.max(0, Math.min(100, (used / total) * 100));
}

export function diskPercent(disk: DiskSample): number {
  return percent(disk.total - disk.available, disk.total);
}

/** Uptime at minute precision: "3d 4h", "2h 5m", "12m". */
export function uptime(seconds: number): string {
  const s = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds)) : 0;
  const days = Math.floor(s / 86400);
  const hours = Math.floor((s % 86400) / 3600);
  const minutes = Math.floor((s % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

/** Columns a chart needs to show `windowMs` of samples taken every `intervalMs`. */
export function chartCapacity(windowMs: number, intervalMs: number): number {
  const step = Number.isFinite(intervalMs) && intervalMs > 0 ? Math.max(250, intervalMs) : 1000;
  return Math.max(2, Math.min(3600, Math.floor(windowMs / step) + 1));
}

export const cpuSeries = (history: SystemSample[]): number[] => history.map((sample) => sample.cpu);
export const memorySeries = (history: SystemSample[]): number[] => history.map((sample) => percent(sample.memoryUsed, sample.memoryTotal));
export const swapSeries = (history: SystemSample[]): number[] => history.map((sample) => percent(sample.swapUsed, sample.swapTotal));
export const rxSeries = (history: SystemSample[]): number[] => history.map((sample) => sample.netRxPerSec);
export const txSeries = (history: SystemSample[]): number[] => history.map((sample) => sample.netTxPerSec);

/** One series per core of the newest sample; samples with fewer cores read 0. */
export function coreSeries(history: SystemSample[]): number[][] {
  const count = history[history.length - 1]?.cores.length ?? 0;
  return Array.from({ length: count }, (_, core) => history.map((sample) => sample.cores[core] ?? 0));
}

/** Machine CPU split into the agents' share and the rest of the system; each sample's parts add up to its total. */
export function agentSplit(history: SystemSample[]): { agents: number[]; rest: number[] } {
  const agents = history.map((sample) => Math.max(0, Math.min(sample.cpu, sample.agentsCpu)));
  return { agents, rest: history.map((sample, index) => Math.max(0, sample.cpu - agents[index])) };
}

/**
 * One session's CPU and memory over the history, from the first sample that has it; samples where it is
 * missing read 0. `latest` is its entry in the newest sample, or null.
 */
export function sessionSeries(history: SystemSample[], key: string): { cpu: number[]; memory: number[]; latest: AgentProcess | null } {
  const found = history.map((sample) => sample.agents.find((agent) => agent.key === key) ?? null);
  const first = found.findIndex(Boolean);
  const span = first < 0 ? [] : found.slice(first);
  return {
    cpu: span.map((agent) => agent?.cpu ?? 0),
    memory: span.map((agent) => agent?.memory ?? 0),
    latest: found[found.length - 1] ?? null,
  };
}

export interface AgentRow { key: string; name: string; agent: string; pid: number | null; process: AgentProcess | null }

/** The agent id of a session key, `<agent>:<session id>`. */
export function keyAgent(key: string): string {
  const cut = key.indexOf(':');
  return cut > 0 ? key.slice(0, cut) : '';
}

/** A row per known session joined with its process sample, then processes of sessions the list does not know. */
export function agentRows(sessions: { key: string; name: string; agent: string; pid: number | null }[], sample: SystemSample | undefined): AgentRow[] {
  const processes = sample?.agents ?? [];
  const rows: AgentRow[] = sessions.map(({ key, name, agent, pid }) => ({ key, name, agent, pid, process: processes.find((item) => item.key === key) ?? null }));
  const known = new Set(sessions.map((session) => session.key));
  for (const item of processes) {
    if (known.has(item.key)) continue;
    const agent = keyAgent(item.key);
    rows.push({ key: item.key, name: item.key.slice(agent ? agent.length + 1 : 0).slice(0, 8), agent, pid: item.pid, process: item });
  }
  return rows;
}

export function peak(values: number[]): number {
  return values.reduce((top, value) => (Number.isFinite(value) && value > top ? value : top), 0);
}
