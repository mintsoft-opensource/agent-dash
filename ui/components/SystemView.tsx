'use client';

import type { ReactNode } from 'react';
import { agentLabel, agentShort } from '@/lib/agents';
import { clockTime } from '@/lib/format';
import {
  agentRows, agentSplit, bytes, bytesPair, chartCapacity, coreSeries, cpuSeries, diskPercent, LOAD_TEXT, loadLevel, memorySeries, peak, percent, rate, rxSeries,
  swapSeries, SYSTEM_HISTORY_MS, txSeries, uptime, type SystemSample,
} from '@/lib/system';
import { LineChart, Spark } from './charts';
import { AgentGlyph } from './icons';
import { Bar, Panel, Stats, caption, cx, dataCell, dataHead, dataRow, dataTable } from './ui';

const CELL = dataCell;
const HEAD = cx(dataCell, dataHead);
const STICKY = 'sticky top-0 z-1 bg-panel';
const FACT = 'panel flex min-w-0 flex-[1_1_120px] flex-col px-3.5 py-2';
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
        <Panel title="System">
          <p className="text-sm text-muted" role="status">System sampling is off or still starting. Turn it on in Settings, under General.</p>
        </Panel>
      </div>
    );
  }
  const capacity = Math.max(chartCapacity(SYSTEM_HISTORY_MS, intervalMs), history.length);
  const memory = percent(last.memoryUsed, last.memoryTotal);
  const swap = percent(last.swapUsed, last.swapTotal);
  return (
    <div className="@container flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
      <div className="mb-3 flex flex-wrap gap-2">
        <Fact label="Uptime">{uptime(last.uptimeSecs)}</Fact>
        {last.loadAverage && <Fact label="Load" title="1, 5 and 15 minute load average">{last.loadAverage.map((value) => value.toFixed(2)).join(' ')}</Fact>}
        <Fact label="Cores">{last.cores.length}</Fact>
        <Fact label="Sample" title="Time the last sample took to collect">{last.sampleMs.toFixed(1)} ms</Fact>
        <Fact label="Sampled at">{clockTime(last.at)}</Fact>
      </div>
      <div className="grid gap-3 @min-[900px]:grid-cols-2 @min-[1400px]:grid-cols-3">
        <CpuPanel history={history} capacity={capacity} />
        <Panel title="Memory" meta={`${pct(memory)} used`}>
          <div>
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
                  <span className="text-ice">Mem</span> {bytesPair(history[index].memoryUsed, history[index].memoryTotal)}
                  {history[index].swapTotal > 0 && (
                    <>
                      <br />
                      <span className="text-pink">Swap</span> {bytesPair(history[index].swapUsed, history[index].swapTotal)}
                    </>
                  )}
                </>
              )}
            />
          </div>
          <div className="mt-3">
            <Stats
              items={[
                ['Used', bytes(last.memoryUsed), LOAD_TEXT[loadLevel(memory)]],
                ['Total', bytes(last.memoryTotal)],
                ['Free', bytes(Math.max(0, last.memoryTotal - last.memoryUsed))],
                ['Swap', last.swapTotal > 0 ? bytesPair(last.swapUsed, last.swapTotal) : 'none', last.swapTotal > 0 ? LOAD_TEXT[loadLevel(swap)] : 'text-muted'],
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
      <div>
        <LineChart
          lines={[{ values: cpuSeries(history), className: 'text-data', area: true }]}
          max={100}
          capacity={capacity}
          height={120}
          peak={() => '100%'}
          axis={AXIS}
          ariaLabel={`CPU ${pct(last.cpu)}`}
          tip={(index) => (
            <>
              <span className="text-muted">{clockTime(history[index].at)}</span> <span className="text-data">CPU</span> {pct(history[index].cpu)}
            </>
          )}
        />
      </div>
      {cores.length > 0 && (
        <>
          <p className={cx(caption, 'mt-4 mb-2')}>Per core</p>
          <ul className="grid max-h-[180px] grid-cols-[repeat(auto-fill,minmax(88px,1fr))] gap-x-3 gap-y-2 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
            {cores.map((values, core) => {
              const value = last.cores[core] ?? 0;
              return (
                <li key={core} className="min-w-0">
                  <div className="num flex items-baseline justify-between text-2xs">
                    <span className="text-muted">C{core}</span>
                    <span className={LOAD_TEXT[loadLevel(value)]}>{Math.round(value)}%</span>
                  </div>
                  <div className="border-b border-line">
                    <Spark values={values} capacity={capacity} max={100} height={20} className="text-data" ariaLabel={`Core ${core} ${Math.round(value)}%`} />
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
    <Panel title="Network" meta={`↓${rate(last.netRxPerSec)} ↑${rate(last.netTxPerSec)}`}>
      <div>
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
            ['↓ Down', rate(last.netRxPerSec), 'text-work'],
            ['↑ Up', rate(last.netTxPerSec), 'text-pink'],
            ['Peak ↓', rate(peak(rx))],
            ['Peak ↑', rate(peak(tx))],
          ]}
        />
      </div>
    </Panel>
  );
}

function DisksPanel({ sample }: { sample: SystemSample }) {
  return (
    <Panel title="Disks" meta={`${sample.disks.length} mounted`} className="@container">
      {sample.disks.length === 0 ? (
        <p className="text-xs text-muted">No disks reported.</p>
      ) : (
        <div className="max-h-[260px] overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          <table className={dataTable}>
            <thead className={STICKY}>
              <tr>
                <th className={HEAD}>Mount</th>
                <th className={cx(HEAD, 'w-[18%] @max-[420px]:hidden')}>Name</th>
                <th className={cx(HEAD, 'w-[96px] text-right')}>Used</th>
                <th className={cx(HEAD, 'w-[18%]')}>Use</th>
                <th className={cx(HEAD, 'w-[82px] text-right @max-[520px]:hidden')}>Read</th>
                <th className={cx(HEAD, 'w-[82px] text-right @max-[520px]:hidden')}>Write</th>
              </tr>
            </thead>
            <tbody>
              {sample.disks.map((disk) => {
                const used = diskPercent(disk);
                const level = loadLevel(used);
                return (
                  <tr key={`${disk.mount}-${disk.name}`} className={dataRow}>
                    <td className={cx(CELL, 'font-mono')} title={disk.mount}>{disk.mount}</td>
                    <td className={cx(CELL, 'text-muted @max-[420px]:hidden')} title={disk.name}>{disk.name || '—'}</td>
                    <td className={cx(CELL, 'text-right')} title={`${bytes(disk.available)} free`}>{bytesPair(disk.total - disk.available, disk.total)}</td>
                    <td className="px-1.5">
                      <span className="flex items-center gap-1.5">
                        <Bar value={used} tone={level} className="min-w-0 flex-1" />
                        <span className={cx('num w-[30px] text-right text-2xs', LOAD_TEXT[level])}>{Math.round(used)}%</span>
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
  const total = split.agents.map((value, index) => value + split.rest[index]);
  const children = rows.reduce((sum, row) => sum + (row.process?.children ?? 0), 0);
  const restCpu = Math.max(0, last.cpu - Math.min(last.cpu, last.agentsCpu));
  return (
    <Panel
      title="Agent processes"
      meta={`${pct(last.agentsCpu)} CPU · ${bytes(last.agentsMemory)}`}
      className="@container col-span-full"
    >
      <div className="grid gap-4 @min-[760px]:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <div className="max-h-[300px] min-h-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          {rows.length === 0 ? (
            <p className="text-xs text-muted">No agent sessions running.</p>
          ) : (
            <table className={dataTable}>
              <thead className={STICKY}>
                <tr>
                  <th className={HEAD}>Session</th>
                  <th className={cx(HEAD, 'w-[82px] @max-[480px]:hidden')}>Agent</th>
                  <th className={cx(HEAD, 'w-[60px] text-right @max-[400px]:hidden')}>PID</th>
                  <th className={cx(HEAD, 'w-[60px] text-right')}>CPU</th>
                  <th className={cx(HEAD, 'w-[74px] text-right')}>Memory</th>
                  <th className={cx(HEAD, 'w-[60px] text-right @max-[400px]:hidden')} title="Child processes">Child</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.key} className={dataRow}>
                    <td className={cx(CELL, 'font-medium')} title={`${row.name}\n${row.key}`}>{row.name}</td>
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
              <tfoot className="sticky bottom-0 bg-panel">
                <tr>
                  <td className={cx(CELL, 'border-t border-line-strong font-medium text-soft')} colSpan={3}>Total · {rows.length} session{rows.length === 1 ? '' : 's'}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right')}>{pct(last.agentsCpu)}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right')}>{bytes(last.agentsMemory)}</td>
                  <td className={cx(CELL, 'border-t border-line-strong text-right @max-[400px]:hidden')}>{children}</td>
                </tr>
              </tfoot>
            </table>
          )}
        </div>
        <div className="min-w-0">
          <p className="mb-2 flex flex-wrap gap-x-4 text-2xs text-muted">
            <span><i className="mr-1.5 inline-block size-2 rounded-full bg-work align-middle" />Agents <span className="num text-fg">{pct(Math.min(last.cpu, last.agentsCpu))}</span></span>
            <span><i className="mr-1.5 inline-block size-2 rounded-full bg-muted align-middle" />Rest of system <span className="num text-fg">{pct(restCpu)}</span></span>
          </p>
          <LineChart
            lines={[
              { values: total, className: 'text-muted', area: true },
              { values: split.agents, className: 'text-work', area: true },
            ]}
            max={100}
            capacity={capacity}
            height={110}
            peak={() => '100%'}
            axis={AXIS}
            ariaLabel={`CPU: agents ${pct(Math.min(last.cpu, last.agentsCpu))}, rest of system ${pct(restCpu)}`}
            tip={(index) => (
              <>
                <span className="text-muted">{clockTime(history[index].at)}</span>
                <br />
                <span className="text-work">Agents</span> {pct(split.agents[index])}
                <br />
                <span className="text-muted">Rest</span> {pct(split.rest[index])}
              </>
            )}
          />
        </div>
      </div>
    </Panel>
  );
}

/** One fact about the machine in the strip above the charts. */
function Fact({ label, title, children }: { label: string; title?: string; children: ReactNode }) {
  return (
    <div className={FACT} title={title}>
      <span className={caption}>{label}</span>
      <span className="num truncate text-base">{children}</span>
    </div>
  );
}
