import { describe, expect, it } from 'vitest';
import {
  agentRows, agentSplit, keyAgent, bytes, bytesPair, chartCapacity, coreSeries, cpuSeries, diskPercent, loadLevel, LOAD_TEXT, memorySeries, peak, percent, pushSample,
  rate, rxSeries, sessionSeries, shareOfLoad, swapSeries, SYSTEM_HISTORY_MS, txSeries, uptime, type AgentProcess, type SystemSample,
} from './system';

const GB = 1024 ** 3;

const sample = (at: number, patch: Partial<SystemSample> = {}): SystemSample => ({
  at, cpu: 20, cores: [10, 30], memoryUsed: 8 * GB, memoryTotal: 32 * GB, swapUsed: 0, swapTotal: 0, disks: [], netRxPerSec: 100, netTxPerSec: 50,
  loadAverage: null, uptimeSecs: 3600, agents: [], agentsCpu: 0, agentsMemory: 0, sampleMs: 12, ...patch,
});

const proc = (key: string, cpu: number, memory = GB): AgentProcess => ({ key, pid: 42, cpu, memory, children: 2, memoryShare: 3, processes: [] });

describe('pushSample', () => {
  it('keeps the process lists only on the newest sample', () => {
    const listed = (at: number) => sample(at, { agents: [{ ...proc('a', 5), processes: [{ pid: 42, name: 'claude', cpu: 5, memory: GB }] }] });
    const history = pushSample(pushSample([], listed(1000)), listed(2000));
    expect(history.map((item) => item.agents[0].processes.length)).toEqual([0, 1]);
    expect(history[0].agents[0].cpu).toBe(5);
    const quiet = pushSample(history, sample(3000));
    expect(quiet[0]).toBe(history[0]);
  });

  it('gives a session its part of the load in use', () => {
    expect(shareOfLoad(5, 20)).toBe(25);
    expect(shareOfLoad(30, 20)).toBe(100);
    expect(shareOfLoad(0.2, 0.5)).toBeNull();
  });

  it('appends and keeps only the window before the newest sample', () => {
    let history: SystemSample[] = [];
    for (let at = 0; at <= 20 * 60_000; at += 60_000) history = pushSample(history, sample(at));
    expect(history.length).toBe(11);
    expect(history[0].at).toBe(10 * 60_000);
    expect(history[history.length - 1].at).toBe(20 * 60_000);
    expect(SYSTEM_HISTORY_MS).toBe(600_000);
  });

  it('does not mutate the input', () => {
    const history = [sample(1000)];
    const next = pushSample(history, sample(2000));
    expect(history.length).toBe(1);
    expect(next.length).toBe(2);
  });

  it('inserts late samples in order and replaces samples with the same time', () => {
    let history = [sample(1000), sample(3000)];
    history = pushSample(history, sample(2000));
    expect(history.map((item) => item.at)).toEqual([1000, 2000, 3000]);
    history = pushSample(history, sample(500));
    expect(history.map((item) => item.at)).toEqual([500, 1000, 2000, 3000]);
    history = pushSample(history, sample(3000, { cpu: 99 }));
    expect(history.map((item) => item.at)).toEqual([500, 1000, 2000, 3000]);
    expect(history[3].cpu).toBe(99);
    history = pushSample(history, sample(2000, { cpu: 77 }));
    expect(history.map((item) => item.cpu)).toEqual([20, 20, 77, 99]);
  });

  it('survives clock jumps', () => {
    const history = [sample(1_000_000), sample(1_001_000)];
    expect(pushSample(history, sample(5_000)).map((item) => item.at)).toEqual([5_000]);
    expect(pushSample(history, sample(9_000_000)).map((item) => item.at)).toEqual([9_000_000]);
    expect(pushSample(history, sample(2000), 1000).map((item) => item.at)).toEqual([2000]);
  });
});

describe('system format', () => {
  it('grades load', () => {
    expect(loadLevel(10)).toBe('ok');
    expect(loadLevel(79.9)).toBe('ok');
    expect(loadLevel(80)).toBe('warn');
    expect(loadLevel(95)).toBe('crit');
    expect(loadLevel(Number.NaN)).toBe('ok');
    expect(LOAD_TEXT.warn).toBe('text-amber');
    expect(LOAD_TEXT.crit).toBe('text-red');
  });

  it('formats bytes and rates', () => {
    expect(bytes(0)).toBe('0 B');
    expect(bytes(512)).toBe('512 B');
    expect(bytes(80 * 1024)).toBe('80 KB');
    expect(bytes(1.2 * GB)).toBe('1.2 GB');
    expect(bytes(512 * GB)).toBe('512 GB');
    expect(bytes(-5)).toBe('0 B');
    expect(rate(3.4 * 1024 * 1024)).toBe('3.4 MB/s');
    expect(rate(null)).toBe('—');
    expect(bytesPair(19.5 * GB, 32 * GB)).toBe('19.5/32 GB');
    expect(bytesPair(0, 0)).toBe('0/0 B');
  });

  it('computes percentages', () => {
    expect(percent(1, 4)).toBe(25);
    expect(percent(5, 0)).toBe(0);
    expect(percent(9, 4)).toBe(100);
    expect(diskPercent({ name: 'C', mount: 'C:\\', total: 100, available: 25, readPerSec: null, writePerSec: null })).toBe(75);
  });

  it('formats uptime and chart capacity', () => {
    expect(uptime(59)).toBe('0m');
    expect(uptime(125 * 60)).toBe('2h 5m');
    expect(uptime(3 * 86400 + 4 * 3600 + 120)).toBe('3d 4h');
    expect(chartCapacity(600_000, 2000)).toBe(301);
    expect(chartCapacity(600_000, 60_000)).toBe(11);
    expect(chartCapacity(600_000, 0)).toBe(601);
    expect(chartCapacity(600_000, 1)).toBe(2401);
    expect(chartCapacity(1000, 60_000)).toBe(2);
  });
});

describe('system series', () => {
  const history = [
    sample(1000, { cpu: 40, cores: [10], swapUsed: GB, swapTotal: 4 * GB, agentsCpu: 10, agents: [proc('a', 10)] }),
    sample(2000, { cpu: 50, cores: [20, 60], netRxPerSec: 300, agentsCpu: 70, agents: [proc('b', 5)] }),
    sample(3000, { cpu: 30, cores: [30, 40], agentsCpu: 12, agents: [proc('a', 12, 2 * GB), proc('b', 1)] }),
  ];

  it('extracts machine series', () => {
    expect(cpuSeries(history)).toEqual([40, 50, 30]);
    expect(memorySeries(history)).toEqual([25, 25, 25]);
    expect(swapSeries(history)).toEqual([25, 0, 0]);
    expect(rxSeries(history)).toEqual([100, 300, 100]);
    expect(txSeries(history)).toEqual([50, 50, 50]);
    expect(coreSeries(history)).toEqual([[10, 20, 30], [0, 60, 40]]);
    expect(coreSeries([])).toEqual([]);
    expect(peak(rxSeries(history))).toBe(300);
    expect(peak([])).toBe(0);
  });

  it('splits CPU between agents and the rest', () => {
    expect(agentSplit(history)).toEqual({ agents: [10, 50, 12], rest: [30, 0, 18] });
  });

  it('follows one session', () => {
    expect(sessionSeries(history, 'a')).toEqual({ cpu: [10, 0, 12], memory: [GB, 0, 2 * GB], latest: proc('a', 12, 2 * GB) });
    expect(sessionSeries(history, 'b').cpu).toEqual([5, 1]);
    expect(sessionSeries(history.slice(0, 1), 'b')).toEqual({ cpu: [], memory: [], latest: null });
    expect(sessionSeries([], 'a').latest).toBeNull();
  });

  it('joins sessions with process samples', () => {
    const rows = agentRows([{ key: 'a', name: 'alpha', agent: 'claude', pid: 1 }, { key: 'z', name: 'zed', agent: 'codex', pid: null }], history[2]);
    expect(rows.map((row) => [row.name, row.process?.cpu ?? null])).toEqual([['alpha', 12], ['zed', null], ['b', 1]]);
    expect(agentRows([{ key: 'a', name: 'alpha', agent: 'claude', pid: 1 }], undefined)[0].process).toBeNull();
    const unknown = agentRows([], sample(1, { agents: [proc('codex:0199abcdef12', 3)] }))[0];
    expect([unknown.key, unknown.agent, unknown.name, unknown.pid]).toEqual(['codex:0199abcdef12', 'codex', '0199abcd', 42]);
  });

  it('reads the agent of a session key', () => {
    expect(keyAgent('codex:abc')).toBe('codex');
    expect(keyAgent('claude:a:b')).toBe('claude');
    expect(keyAgent('plain')).toBe('');
  });
});
