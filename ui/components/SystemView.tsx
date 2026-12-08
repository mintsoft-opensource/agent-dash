'use client';

import { agentLabel, agentShort } from '@/lib/agents';
import { clockTime } from '@/lib/format';
import {
  agentRows, agentSplit, bytes, bytesPair, chartCapacity, coreSeries, cpuSeries, diskPercent, LOAD_TEXT, loadLevel, memorySeries, peak, percent, rate, rxSeries,
  swapSeries, SYSTEM_HISTORY_MS, txSeries, uptime, type SystemSample,
} from '@/lib/system';
import { BarChart, LineChart, Spark } from './charts';
import { AgentGlyph } from './icons';
import { Bar, Panel, Stats, caption, cx } from './ui';

const GLOW = '[&_polyline]:drop-shadow-[0_0_3px_currentColor]';
const CELL = 'truncate px-1.5 leading-[24px]';
const HEAD = cx(CELL, 'border-b border-line-strong font-semibold');
const MINUTES = Math.round(SYSTEM_HISTORY_MS / 60_000);
const AXIS = [`-${MINUTES}m`, `-${Math.round(MINUTES / 2)}m`, 'now'];

interface SessionRef { key: string; name: string; agent: string; pid: number | null }

interface Props {
  history: SystemSample[];
  sessions: SessionRef[];
  intervalMs: number;
}

const pct = (value: number) => `${value.toFixed(value < 10 ? 1 : 0)}%`;

export function SystemView({ history, sessions, intervalMs }: Props) {
  const last = history[history.length - 1];
  if (!last) {
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <Panel title="SYSTEM">
          <p className="text-[11.5px] text-muted" role="status">System sampling is off or still starting — enable it in Settings › General</p>
        </Panel>
      </div>
    );
  }
  const capacity = Math.max(chartCapacity(SYSTEM_HISTORY_MS, intervalMs), history.length);
  const memory = percent(last.memoryUsed, last.memoryTotal);
  const swap = percent(last.swapUsed, last.swapTotal);
  return (
    <div className="@container flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
      <div className="mb-3 flex flex-wrap items-baseline gap-x-6 gap-y-1 rounded-lg border border-line bg-panel px-4 py-2 text-[11.5px] tabular-nums">
        <span><span className={cx(caption, 'mr-2')}>UPTIME</span>{uptime(last.uptimeSecs)}</span>
        {last.loadAverage && (
          <span title="1, 5 and 15 minute load average"><span className={cx(caption, 'mr-2')}>LOAD</span>{last.loadAverage.map((value) => value.toFixed(2)).join(' ')}</span>
        )}
        <span><span className={cx(caption, 'mr-2')}>CORES</span>{last.cores.length}</span>
        <span title="Time the last sample took to collect"><span className={cx(caption, 'mr-2')}>SAMPLE</span>{last.sampleMs.toFixed(1)} ms</span>
        <span className="text-muted"><span className={cx(caption, 'mr-2')}>AT</span>{clockTime(last.at)}</span>
      </div>
      <div className="grid gap-3 @min-[900px]:grid-cols-2 @min-[1400px]:grid-cols-3">
        <CpuPanel history={history} capacity={capacity} />
        <Panel title="MEMORY" meta={`${pct(memory)} used`}>
          <div className={GLOW}>
            <LineChart
              lines={[
                { values: memorySeries(history), className: 'text-ice', area: true },
                ...(last.swapTotal > 0 ? [{ values: swapSeries(history), className: 'text-pink', area: true }] : []),
              ]}
              max={100}
              capacity={capacity}
              height={120}
              peak={() => '100%'}
              axis={AXIS}
              ariaLabel={`Memory ${pct(memory)} used${last.swapTotal > 0 ? `, swap ${pct(swap)} used` : ''}`}
              tip={(index) => (
                <>
                  <span className="text-muted">{clockTime(history[index].at)}</span>
                  <br />
                  <span className="text-ice">MEM</span> {bytesPair(history[index].memoryUsed, history[index].memoryTotal)}
                  {history[index].swapTotal > 0 && (
                    <>
                      <br />
                      <span className="text-pink">SWAP</span> {bytesPair(history[index].swapUsed, history[index].swapTotal)}
                    </>
                  )}
                </>
              )}
            />
          </div>
          <div className="mt-3">
            <Stats
              items={[
                ['USED', bytes(last.memoryUsed), LOAD_TEXT[loadLevel(memory)]],
                ['TOTAL', bytes(last.memoryTotal)],
                ['FREE', bytes(Math.max(0, last.memoryTotal - last.memoryUsed))],
                ['SWAP', last.swapTotal > 0 ? bytesPair(last.swapUsed, last.swapTotal) : 'none', last.swapTotal > 0 ? LOAD_TEXT[loadLevel(swap)] : 'text-muted'],
              ]}
            />
          </div>
        </Panel>
        <NetworkPanel history={history} capacity={capacity} />
        <DisksPanel sample={last} />
        <AgentsPanel history={history} sessions={sessions} capacity={capacity} />
      </div>
    </div>
  );
}

function CpuPanel({ history, capacity }: { history: SystemSample[]; capacity: number }) {
  const last = history[history.length - 1];
  const cores = coreSeries(history);
  return (
    <Panel title="CPU" meta={<span className={LOAD_TEXT[loadLevel(last.cpu)]}>{pct(last.cpu)}</span>}>
      <div className={GLOW}>
        <LineChart
          lines={[{ values: cpuSeries(history), className: 'text-phosphor', area: true }]}
          max={100}
          capacity={capacity}
          height={120}
          peak={() => '100%'}
          axis={AXIS}
          ariaLabel={`CPU ${pct(last.cpu)}`}
          tip={(index) => (
            <>
              <span className="text-muted">{clockTime(history[index].at)}</span> <span className="text-phosphor">CPU</span> {pct(history[index].cpu)}
            </>
          )}
        />
      </div>
      {cores.length > 0 && (
        <>
          <p className={cx(caption, 'mt-3 mb-1.5')}>PER CORE</p>
          <ul className="grid max-h-[180px] grid-cols-[repeat(auto-fill,minmax(88px,1fr))] gap-x-3 gap-y-1.5 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
            {cores.map((values, core) => {
              const value = last.cores[core] ?? 0;
              return (
                <li key={core} className="min-w-0">
                  <div className="flex items-baseline justify-between text-[10px] tabular-nums">
                    <span className="text-muted">C{core}</span>
                    <span className={LOAD_TEXT[loadLevel(value)]}>{Math.round(value)}%</span>
                  </div>
                  <div className={cx('border-b border-line', GLOW)}>
                    <Spark values={values} capacity={capacity} max={100} height={20} className="text-phosphor" ariaLabel={`Core ${core} ${Math.round(value)}%`} />
                  </div>
                </li>
              );
            })}
          </ul>
        </>
      )}
    </Panel>
  );
}

function NetworkPanel({ history, capacity }: { history: SystemSample[]; capacity: number }) {
  const last = history[history.length - 1];
  const rx = rxSeries(history);
  const tx = txSeries(history);
  return (
    <Panel title="NETWORK" meta={`↓${rate(last.netRxPerSec)} ↑${rate(last.netTxPerSec)}`}>
      <div className={GLOW}>
        <LineChart
          lines={[
            { values: rx, className: 'text-work', area: true },
            { values: tx, className: 'text-pink' },
          ]}
          max={Math.max(1024, peak(rx), peak(tx))}
          capacity={capacity}
          height={120}
          peak={(top) => rate(top)}
          axis={AXIS}
          ariaLabel={`Network down ${rate(last.netRxPerSec)}, up ${rate(last.netTxPerSec)}`}
          tip={(index) => (
            <>
              <span className="text-muted">{clockTime(history[index].at)}</span>
              <br />
              <span className="text-work">↓ RX</span> {rate(history[index].netRxPerSec)}
              <br />
              <span className="text-pink">↑ TX</span> {rate(history[index].netTxPerSec)}
            </>
          )}
        />
      </div>
      <div className="mt-3">
        <Stats
          items={[
            ['↓ DOWN', rate(last.netRxPerSec), 'text-work'],
            ['↑ UP', rate(last.netTxPerSec), 'text-pink'],
            ['PEAK ↓', rate(peak(rx))],
            ['PEAK ↑', rate(peak(tx))],
          ]}
        />
      </div>
    </Panel>
  );
}

function DisksPanel({ sample }: { sample: SystemSample }) {
  return (
    <Panel title="DISKS" meta={`${sample.disks.length} mounted`} className="@container">
      {sample.disks.length === 0 ? (
        <p className="text-[11px] text-muted">No disks reported.</p>
      ) : (
        <div className="max-h-[260px] overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          <table className="w-full table-fixed border-collapse text-[11px] tabular-nums">
            <thead className="sticky top-0 z-1 bg-surface text-left font-display text-[9.5px] tracking-[0.2em] text-muted">
              <tr>
                <th className={HEAD}>MOUNT</th>
                <th className={cx(HEAD, 'w-[18%] @max-[420px]:hidden')}>NAME</th>
                <th className={cx(HEAD, 'w-[13ch] text-right')}>USED</th>
                <th className={cx(HEAD, 'w-[18%]')}>USE</th>
                <th className={cx(HEAD, 'w-[11ch] text-right @max-[520px]:hidden')}>READ</th>
                <th className={cx(HEAD, 'w-[11ch] text-right @max-[520px]:hidden')}>WRITE</th>
              </tr>
            </thead>
            <tbody>
              {sample.disks.map((disk) => {
                const used = diskPercent(disk);
                const level = loadLevel(used);
                return (
                  <tr key={`${disk.mount}-${disk.name}`} className="border-b border-line/40">
                    <td className={CELL} title={disk.mount}>{disk.mount}</td>
                    <td className={cx(CELL, 'text-muted @max-[420px]:hidden')} title={disk.name}>{disk.name || '—'}</td>
                    <td className={cx(CELL, 'text-right')} title={`${bytes(disk.available)} free`}>{bytesPair(disk.total - disk.available, disk.total)}</td>
                    <td className="px-1.5">
                      <span className="flex items-center gap-1.5">
                        <Bar value={used} tone={level} className="min-w-0 flex-1" />
                        <span className={cx('w-[4ch] text-right text-[10px]', LOAD_TEXT[level])}>{Math.round(used)}%</span>
                      </span>
                    </td>
                    <td className={cx(CELL, 'text-right @max-[520px]:hidden', disk.readPerSec === null && 'text-muted')}>{rate(disk.readPerSec)}</td>
                    <td className={cx(CELL, 'text-right @max-[520px]:hidden', disk.writePerSec === null && 'text-muted')}>{rate(disk.writePerSec)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </Panel>
  );
}

function AgentsPanel({ history, sessions, capacity }: { history: SystemSample[]; sessions: SessionRef[]; capacity: number }) {
  const last = history[history.length - 1];
  const rows = agentRows(sessions, last);
  const split = agentSplit(history);
  const pad = Math.max(0, capacity - history.length);
  const padded = (values: number[]) => [...Array<number>(pad).fill(0), ...values];
  const children = rows.reduce((sum, row) => sum + (row.process?.children ?? 0), 0);
  const restCpu = Math.max(0, last.cpu - Math.min(last.cpu, last.agentsCpu));
  return (
    <Panel
      title="AGENT PROCESSES"
      meta={`${pct(last.agentsCpu)} CPU · ${bytes(last.agentsMemory)}`}
      className="@container col-span-full"
    >
      <div className="grid gap-4 @min-[760px]:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <div className="max-h-[300px] min-h-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          {rows.length === 0 ? (
            <p className="text-[11px] text-muted">No agent sessions running.</p>
          ) : (
            <table className="w-full table-fixed border-collapse text-[11px] tabular-nums">
              <thead className="sticky top-0 z-1 bg-surface text-left font-display text-[9.5px] tracking-[0.2em] text-muted">
                <tr>
                  <th className={HEAD}>SESSION</th>
                  <th className={cx(HEAD, 'w-[11ch] @max-[480px]:hidden')}>AGENT</th>
                  <th className={cx(HEAD, 'w-[8ch] text-right @max-[400px]:hidden')}>PID</th>
                  <th className={cx(HEAD, 'w-[8ch] text-right')}>CPU</th>
                  <th className={cx(HEAD, 'w-[10ch] text-right')}>MEMORY</th>
                  <th className={cx(HEAD, 'w-[8ch] text-right @max-[400px]:hidden')} title="Child processes">CHILD</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.key} className="border-b border-line/40">
                    <td className={CELL} title={`${row.name}\n${row.key}`}>{row.name}</td>
                    <td className={cx(CELL, 'text-muted @max-[480px]:hidden')} title={agentLabel(row.agent)}>
                      <span className="flex min-w-0 items-center gap-1">
                        <AgentGlyph agent={row.agent} />
                        <span className="truncate">{agentShort(row.agent)}</span>
                      </span>
                    </td>
                    <td className={cx(CELL, 'text-right text-muted @max-[400px]:hidden')}>{row.process?.pid ?? row.pid ?? '—'}</td>
                    <td className={cx(CELL, 'text-right', row.process ? LOAD_TEXT[loadLevel(row.process.cpu)] : 'text-muted')}>{row.process ? pct(row.process.cpu) : '—'}</td>
                    <td className={cx(CELL, 'text-right', !row.process && 'text-muted')}>{row.process ? bytes(row.process.memory) : '—'}</td>
                    <td className={cx(CELL, 'text-right @max-[400px]:hidden', !row.process && 'text-muted')}>{row.process ? row.process.children : '—'}</td>
                  </tr>
                ))}
              </tbody>
              <tfoot className="sticky bottom-0 bg-surface">
                <tr>
                  <td className={cx(CELL, caption, 'border-t border-line-strong')} colSpan={3}>TOTAL · {rows.length} SESSION{rows.length === 1 ? '' : 'S'}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right')}>{pct(last.agentsCpu)}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right')}>{bytes(last.agentsMemory)}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right @max-[400px]:hidden')}>{children}</td>
                </tr>
              </tfoot>
            </table>
          )}
        </div>
        <div className="min-w-0">
          <p className={cx(caption, 'mb-1.5 flex flex-wrap gap-x-3')}>
            <span><i className="mr-1 inline-block size-2 bg-work align-middle" />AGENTS {pct(Math.min(last.cpu, last.agentsCpu))}</span>
            <span><i className="mr-1 inline-block size-2 bg-phosphor-dim align-middle" />REST OF SYSTEM {pct(restCpu)}</span>
          </p>
          <BarChart
            stacks={[
              { values: padded(split.agents), className: 'fill-work' },
              { values: padded(split.rest), className: 'fill-phosphor-dim' },
            ]}
            max={100}
            height={110}
            peak={() => '100%'}
            axis={AXIS}
            ariaLabel={`CPU: agents ${pct(Math.min(last.cpu, last.agentsCpu))}, rest of system ${pct(restCpu)}`}
            tip={(index) => {
              const at = index - pad;
              if (at < 0) return <span className="text-muted">no sample</span>;
              return (
                <>
                  <span className="text-muted">{clockTime(history[at].at)}</span>
                  <br />
                  <span className="text-work">AGENTS</span> {pct(split.agents[at])}
                  <br />
                  <span className="text-phosphor-dim">REST</span> {pct(split.rest[at])}
                </>
              );
            }}
          />
        </div>
      </div>
    </Panel>
  );
}
