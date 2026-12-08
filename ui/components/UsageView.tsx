'use client';

import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { agentLabel } from '@/lib/agents';
import { NO_COST, clockTime, resumeTitle, shortModel, shortPath, since, tokens, usd } from '@/lib/format';
import type { Usage } from '@/lib/types';
import {
  ESTIMATE_NOTE, METRICS, PRESETS, WEEKDAYS, allowedGroups, blockState, buildQuery, cacheHitRatio, cacheTokens, folderName, formatMetric, freshTokens, splitProject,
  heatmapPeak, hourLabels, hourMinute, localDay, parseDay, passFinished, pollDelay, presetRange, progressFraction, progressLabel, rankGroups, seriesAxis,
  seriesPeak, seriesStacks, shortId, topSessions, validateRange,
  type Block, type ExportFormat, type Group, type GroupBy, type Metric, type Preset, type StackPart, type Totals, type UsageApi, type UsageOverview,
  type UsageProgress, type UsageReport,
} from '@/lib/usage';
import { BarChart, Heatmap } from './charts';
import { AgentGlyph } from './icons';
import { Bar, Panel, button, caption, cx, fieldInput } from './ui';

const HERO = 'min-w-0 rounded-md border border-line bg-field/60 px-3 pt-2 pb-2.5';
const HERO_VALUE = 'truncate font-display text-[22px] leading-[1.15] font-semibold tracking-[0.04em] tabular-nums';
const CELL = 'truncate px-1.5 leading-[24px]';
const HEAD = 'sticky top-0 z-1 bg-surface text-left font-display text-[9.5px] tracking-[0.2em] text-muted';
const TH = 'border-b border-line-strong font-semibold';
const PART_FILL: Record<StackPart, string> = { cost: 'fill-phosphor', fresh: 'fill-phosphor', cache: 'fill-phosphor-dim' };
const GROUP_LABEL: Record<GroupBy, string> = { day: 'DAY', week: 'WEEK', month: 'MONTH' };
const RELOAD_WHILE_INDEXING_MS = 10_000;
const TOP_SESSIONS = 50;

interface Props {
  api: UsageApi;
  onToast: (toast: { ok: boolean; message: string }) => void;
  onCopy: (text: string, label: string) => void;
}

export function UsageView({ api, onToast, onCopy }: Props) {
  const [today, setToday] = useState(() => localDay(new Date()));
  const [now, setNow] = useState(() => Date.now());
  const [preset, setPreset] = useState<Preset>('7d');
  const [draft, setDraft] = useState(() => presetRange('7d', new Date()));
  const [custom, setCustom] = useState(draft);
  const [group, setGroup] = useState<GroupBy>('day');
  const [metric, setMetric] = useState<Metric>('cost');
  const [progress, setProgress] = useState<UsageProgress | null>(null);
  const [overview, setOverview] = useState<UsageOverview | null>(null);
  const [report, setReport] = useState<UsageReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [generation, setGeneration] = useState(0);
  const [pollKey, setPollKey] = useState(0);
  const [exportOpen, setExportOpen] = useState(false);
  const previous = useRef<UsageProgress | null>(null);
  const exportRef = useRef<HTMLDivElement>(null);

  const todayDate = parseDay(today) ?? new Date();
  const draftError = preset === 'custom' ? validateRange(draft.from, draft.to, todayDate) : null;
  const range = preset === 'custom' ? custom : presetRange(preset, todayDate);
  const groups = allowedGroups(range.from, range.to);
  const { from, to, group: appliedGroup } = buildQuery(range.from, range.to, group);
  const query = useMemo(() => ({ from, to, group: appliedGroup }), [from, to, appliedGroup]);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    Promise.all([api.overview(), api.report(query)])
      .then(
        ([nextOverview, nextReport]) => {
          if (!alive) return;
          setOverview(nextOverview);
          setReport(nextReport);
          setError(null);
        },
        (reason) => alive && setError(String(reason)),
      )
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [api, query, generation]);

  useEffect(() => {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let lastReload = Date.now();
    const tick = () =>
      api.progress().then(
        (next) => {
          if (!alive) return;
          if (passFinished(previous.current, next) || (next.running && Date.now() - lastReload >= RELOAD_WHILE_INDEXING_MS)) {
            lastReload = Date.now();
            setGeneration((value) => value + 1);
          }
          previous.current = next;
          setProgress(next);
          setNow(Date.now());
          setToday(localDay(new Date()));
          timer = setTimeout(tick, pollDelay(next));
        },
        () => {
          if (alive) timer = setTimeout(tick, pollDelay(previous.current));
        },
      );
    void tick();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, pollKey]);

  useEffect(() => {
    if (!exportOpen) return;
    const close = (event: PointerEvent) => {
      if (!exportRef.current?.contains(event.target as Node)) setExportOpen(false);
    };
    document.addEventListener('pointerdown', close);
    return () => document.removeEventListener('pointerdown', close);
  }, [exportOpen]);

  const editDraft = (patch: Partial<{ from: string; to: string }>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    if (!validateRange(next.from, next.to, todayDate)) setCustom(next);
  };

  const pickPreset = (next: Preset) => {
    if (next === 'custom' && preset !== 'custom') {
      setDraft(range);
      setCustom(range);
    }
    setPreset(next);
  };

  const refresh = () =>
    api.refresh().then(
      () => {
        setPollKey((value) => value + 1);
        setGeneration((value) => value + 1);
      },
      (reason) => onToast({ ok: false, message: `Refresh failed: ${String(reason)}` }),
    );

  const exportAs = (format: ExportFormat, action: 'save' | 'copy') => {
    setExportOpen(false);
    const name = format.toUpperCase();
    const failed = (reason: unknown) => onToast({ ok: false, message: `${name} export failed: ${String(reason)}` });
    if (action === 'copy') api.exportText(query, format).then((text) => onCopy(text, `${name} export`), failed);
    else api.exportSave(query, format).then((saved) => saved && onToast({ ok: true, message: `Saved ${name} export` }), failed);
  };

  const partial = progress?.running ?? false;
  const empty = report !== null && report.total.messages === 0;
  const retry = () => setGeneration((value) => value + 1);

  return (
    <div className="grid min-h-0 flex-1 content-start gap-3 overflow-x-hidden overflow-y-auto pr-1 [scrollbar-width:thin]">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex items-center gap-1.5" role="group" aria-label="Range">
          {PRESETS.map((item) => (
            <button key={item.id} className={button(preset === item.id ? 'on' : 'quiet')} aria-pressed={preset === item.id} onClick={() => pickPreset(item.id)}>
              {item.label}
            </button>
          ))}
        </div>
        {preset === 'custom' && (
          <div className="flex items-center gap-1.5 text-[11px]">
            <input type="date" className={cx(fieldInput, 'py-1 tabular-nums')} aria-label="From" max={today} value={draft.from} onChange={(event) => editDraft({ from: event.target.value })} />
            <span className="text-muted">–</span>
            <input type="date" className={cx(fieldInput, 'py-1 tabular-nums')} aria-label="To" max={today} value={draft.to} onChange={(event) => editDraft({ to: event.target.value })} />
            {draftError && <span className="text-[10.5px] text-red" role="alert">{draftError}</span>}
          </div>
        )}
        <div className="flex items-center gap-1.5" role="group" aria-label="Group by">
          <span className={caption}>GROUP</span>
          {groups.map((item) => (
            <button key={item} className={button(appliedGroup === item ? 'on' : 'quiet')} aria-pressed={appliedGroup === item} onClick={() => setGroup(item)}>
              {GROUP_LABEL[item]}
            </button>
          ))}
        </div>
        <div className="relative ml-auto flex items-center gap-1.5" ref={exportRef} onKeyDown={(event) => event.key === 'Escape' && setExportOpen(false)}>
          <button className={button()} onClick={() => void refresh()} title="Ask the indexer to read new transcript data now">REFRESH</button>
          <button className={button(exportOpen ? 'on' : 'plain')} aria-haspopup="menu" aria-expanded={exportOpen} onClick={() => setExportOpen((open) => !open)} disabled={!report}>
            EXPORT
          </button>
          {exportOpen && (
            <div className="absolute top-full right-0 z-10 mt-1.5 grid grid-cols-[auto_auto_auto] items-center gap-1.5 rounded-md border border-line-strong bg-surface p-2.5 shadow-lg shadow-phosphor/10" role="menu">
              {(['csv', 'json'] as const).map((format) => [
                <span key={`${format}-label`} className={cx(caption, 'pr-1')}>{format.toUpperCase()}</span>,
                <button key={`${format}-save`} role="menuitem" className={button('quiet')} onClick={() => exportAs(format, 'save')} title={`Save the ${from} – ${to} report as ${format.toUpperCase()}`}>SAVE…</button>,
                <button key={`${format}-copy`} role="menuitem" className={button('quiet')} onClick={() => exportAs(format, 'copy')} title={`Copy the ${from} – ${to} report as ${format.toUpperCase()}`}>COPY</button>,
              ])}
            </div>
          )}
        </div>
      </div>

      {progress?.running && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border border-amber/40 bg-amber/5 px-3 py-1.5" role="status">
          <span className="font-display text-[10.5px] tracking-[0.2em] text-amber tabular-nums">{progressLabel(progress)}</span>
          <Bar value={progressFraction(progress) * 100} tone="warn" className="min-w-[80px] flex-1" />
          <span className="text-[10.5px] text-muted">numbers are partial until indexing finishes</span>
        </div>
      )}
      {progress?.error && <p className="text-[11px] text-red">Indexer error: {progress.error}</p>}
      {error && report && (
        <p className="flex items-center gap-3 text-[11px] text-red" role="alert">
          {error}
          <button className={button('crit')} onClick={retry}>RETRY</button>
        </p>
      )}

      {!report && error ? (
        <Panel title="USAGE">
          <p className="text-red" role="alert">{error}</p>
          <button className={cx(button('crit'), 'mt-2.5')} onClick={retry}>RETRY</button>
        </Panel>
      ) : !report || !overview ? (
        <Panel title="USAGE">
          <p className="text-muted" role="status">Loading usage…</p>
        </Panel>
      ) : (
        <>
          <div className="grid grid-cols-4 gap-2 max-[1100px]:grid-cols-2">
            <TotalsTile label="TODAY" totals={overview.today} partial={partial} />
            <TotalsTile label="LAST 7 DAYS" totals={overview.week} partial={partial} />
            <TotalsTile label="LAST 30 DAYS" totals={overview.month} partial={partial} />
            <BlockTile block={overview.block} now={now} partial={partial} />
          </div>

          <Panel
            title={`USAGE BY ${GROUP_LABEL[report.group]}`}
            meta={`${report.from} – ${report.to} · est. ${usd(report.total.cost, report.total.costPartial)} · ${report.total.messages} msgs${partial ? ' · partial' : ''}${loading ? ' · loading…' : ''}`}
          >
            <div className="mb-2 flex flex-wrap items-center gap-1.5" role="group" aria-label="Metric">
              {METRICS.map((item) => (
                <button key={item.id} className={button(metric === item.id ? 'on' : 'quiet')} aria-pressed={metric === item.id} onClick={() => setMetric(item.id)}>
                  {item.label}
                </button>
              ))}
              {metric === 'all' && (
                <span className="ml-2 flex items-center gap-3 text-[10px] text-muted">
                  <Swatch className="bg-phosphor" label="fresh (input + output)" />
                  <Swatch className="bg-phosphor-dim" label="cache (read + write)" />
                </span>
              )}
            </div>
            {empty ? (
              <p className="py-10 text-center text-muted">{partial ? 'No usage indexed in this range yet' : 'No usage in this range'}</p>
            ) : (
              <BarChart
                stacks={seriesStacks(report.series, metric).map((stack) => ({ values: stack.values, className: PART_FILL[stack.part] }))}
                tip={(index) => <PeriodTip period={report.series[index]} />}
                ariaLabel={`${METRICS.find((item) => item.id === metric)?.label ?? ''} by ${report.group}, ${report.from} to ${report.to}. ${seriesPeak(report.series, metric)}`}
                height={150}
                peak={(top) => formatMetric(top, metric)}
                axis={seriesAxis(report.series)}
              />
            )}
          </Panel>

          {!empty && (
            <>
              <div className="grid grid-cols-3 gap-3 max-[1300px]:grid-cols-1">
                <GroupTable title="BY PROJECT" groups={report.projects} metric={metric} now={now} name={shortPath} path />
                <GroupTable title="BY MODEL" groups={report.models} metric={metric} now={now} name={shortModel} />
                <GroupTable title="BY AGENT" groups={report.sources} metric={metric} now={now} name={agentLabel} agent />
              </div>

              <div className="grid grid-cols-[3fr_2fr] gap-3 max-[1300px]:grid-cols-1">
                <Panel title="TOP SESSIONS BY COST" meta={`${Math.min(TOP_SESSIONS, report.sessions.length)} of ${report.sessions.length}`}>
                  <div className="max-h-[300px] min-w-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
                    <table className="w-full table-fixed border-collapse text-[11px] tabular-nums">
                      <thead className={HEAD}>
                        <tr>
                          <th className={cx(CELL, TH, 'w-[30px]')}><span className="sr-only">Agent</span></th>
                          <th className={cx(CELL, TH)}>PROJECT</th>
                          <th className={cx(CELL, TH, 'w-[10ch]')}>SESSION</th>
                          <th className={cx(CELL, TH, 'w-[11ch] text-right')} title={ESTIMATE_NOTE}>EST. COST</th>
                          <th className={cx(CELL, TH, 'w-[9ch] text-right')}>TOKENS</th>
                          <th className={cx(CELL, TH, 'w-[7ch] text-right')}>MSGS</th>
                          <th className={cx(CELL, TH, 'w-[18ch]')}>TIME</th>
                          <th className={cx(CELL, TH, 'w-[9ch]')}><span className="sr-only">Actions</span></th>
                        </tr>
                      </thead>
                      <tbody>
                        {topSessions(report.sessions, TOP_SESSIONS).map((session) => (
                          <tr key={`${session.agent}:${session.sessionId}`} className="border-b border-line/40">
                            <td className="px-1.5 leading-none"><AgentGlyph agent={session.agent} /></td>
                            <td className={CELL} title={`${agentLabel(session.agent)} · ${session.project}`}>{folderName(session.project)}</td>
                            <td className={cx(CELL, 'text-muted')} title={session.sessionId}>{shortId(session.sessionId)}</td>
                            <td className={cx(CELL, 'text-right')} title={session.cost === null ? NO_COST : undefined}>{usd(session.cost, session.costPartial)}</td>
                            <td className={cx(CELL, 'text-right')} title={usageTitle(session.usage)}>{tokens(freshTokens(session.usage) + cacheTokens(session.usage))}</td>
                            <td className={cx(CELL, 'text-right')}>{session.messages}</td>
                            <td className={cx(CELL, 'text-muted')} title={`${clockTime(session.firstAt)} – ${clockTime(session.lastAt)}`}>
                              {localDay(new Date(session.firstAt)).slice(5)} {hourMinute(session.firstAt)}–{hourMinute(session.lastAt)}
                            </td>
                            <td className="px-1.5 py-0.5 text-right">
                              <button
                                className="cursor-pointer rounded-[4px] border border-line px-1.5 font-display text-[9.5px] tracking-[0.15em] text-muted enabled:hover:border-phosphor enabled:hover:text-phosphor disabled:cursor-default disabled:opacity-35"
                                disabled={!session.resumeCommand}
                                onClick={() => session.resumeCommand && onCopy(session.resumeCommand, 'Resume command')}
                                title={resumeTitle(agentLabel(session.agent), session.resumeCommand)}
                                aria-label={`Copy resume command for session ${shortId(session.sessionId)}`}
                              >
                                RESUME
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </Panel>

                <Panel title="WEEKDAY × HOUR" meta={metric === 'cost' ? 'est. cost' : 'tokens'}>
                  <Heatmap
                    rows={metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens}
                    rowLabels={WEEKDAYS}
                    columnLabels={hourLabels()}
                    tip={(row, column, value) => `${WEEKDAYS[row]} ${String(column).padStart(2, '0')}:00 · ${metric === 'cost' ? `est. ${usd(value)}` : `${tokens(value)} tokens`}`}
                    ariaLabel={`Usage by weekday and hour, ${report.from} to ${report.to}. ${heatmapPeak(metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens, metric)}`}
                  />
                  <p className="mt-2 text-[10px] text-muted">{heatmapPeak(metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens, metric)} · local time</p>
                </Panel>
              </div>
            </>
          )}

          <p className="pb-1 text-[10px] text-muted">
            est. = {ESTIMATE_NOTE}. Fresh = input + output tokens; cache = cache reads + writes.
            {overview.firstAt ? ` Data since ${clockTime(overview.firstAt)} · ${overview.files} files indexed.` : ''}
          </p>
        </>
      )}
    </div>
  );
}

function usageTitle(usage: Usage): string {
  const ratio = cacheHitRatio(usage);
  return [
    `input ${tokens(usage.input)} · output ${tokens(usage.output)}`,
    `cache read ${tokens(usage.cacheRead)} · write ${tokens(usage.cacheWrite5m + usage.cacheWrite1h)}`,
    ratio === null ? '' : `cache hit ${Math.round(ratio * 100)}%`,
  ]
    .filter(Boolean)
    .join('\n');
}

function Swatch({ className, label }: { className: string; label: string }) {
  return (
    <span className="flex items-center gap-1">
      <i className={cx('inline-block size-2 rounded-[2px]', className)} />
      {label}
    </span>
  );
}

function PartialTag({ show }: { show: boolean }) {
  return show ? <span className="text-[9px] tracking-[0.2em] text-amber" title="Indexing is still running; this number will grow">PARTIAL</span> : null;
}

function TileValue({ cost, partial }: { cost: number | null; partial: boolean }) {
  return (
    <p className={cx(HERO_VALUE, 'text-fg')}>
      {usd(cost, partial)}
      <span className="ml-1.5 font-mono text-[11px] font-normal tracking-normal text-muted">est.</span>
    </p>
  );
}

function TotalsTile({ label, totals, partial }: { label: string; totals: Totals; partial: boolean }) {
  const ratio = cacheHitRatio(totals.usage);
  return (
    <div className={HERO} title={`${ESTIMATE_NOTE}\n${usageTitle(totals.usage)}`}>
      <p className="flex items-baseline justify-between gap-2">
        <span className={caption}>{label}</span>
        <PartialTag show={partial} />
      </p>
      <TileValue cost={totals.cost} partial={totals.costPartial} />
      <dl className="mt-0.5 grid grid-cols-[auto_1fr] gap-x-2 text-[11px] leading-[1.45] tabular-nums">
        <dt className={caption}>FRESH</dt>
        <dd className="truncate">{tokens(freshTokens(totals.usage))}</dd>
        <dt className={caption}>CACHE</dt>
        <dd className="truncate">
          {tokens(cacheTokens(totals.usage))}
          {ratio !== null && <span className="text-muted"> · {Math.round(ratio * 100)}% hit</span>}
        </dd>
        <dt className={caption}>MSGS</dt>
        <dd className="truncate">{totals.messages}</dd>
      </dl>
    </div>
  );
}

function BlockTile({ block, now, partial }: { block: Block | null; now: number; partial: boolean }) {
  const state = blockState(block, now);
  return (
    <div className={HERO} title={`A 5-hour window that starts with the first message after the previous window ended.\n${ESTIMATE_NOTE}`}>
      <p className="flex items-baseline justify-between gap-2">
        <span className={caption}>CURRENT 5-HOUR BLOCK</span>
        <PartialTag show={partial} />
      </p>
      {block && state.active ? (
        <>
          <TileValue cost={block.cost} partial={block.costPartial} />
          <p className="mt-0.5 flex items-center gap-2 text-[11px] text-muted tabular-nums">
            <span className="shrink-0">{state.range}</span>
            <Bar value={state.fraction * 100} className="min-w-[30px] flex-1" />
            <span className="shrink-0" title={`${state.elapsed} elapsed`}>{state.left} left</span>
          </p>
          <dl className="mt-0.5 grid grid-cols-[auto_1fr] gap-x-2 text-[11px] leading-[1.45] tabular-nums">
            <dt className={caption}>BURN</dt>
            <dd className="truncate">{block.burnPerHour === null ? '—' : `${usd(block.burnPerHour, block.costPartial)}/h`}</dd>
            <dt className={caption}>PROJECTED</dt>
            <dd className="truncate" title="Estimated cost at the end of the block if the current burn rate holds">{usd(block.projected, block.costPartial)}</dd>
          </dl>
        </>
      ) : (
        <>
          <p className={cx(HERO_VALUE, 'text-muted')}>—</p>
          <p className="text-[11px] text-muted">no active block</p>
        </>
      )}
    </div>
  );
}

function PeriodTip({ period }: { period: UsageReport['series'][number] | undefined }) {
  if (!period) return null;
  return (
    <>
      <b className="font-semibold">{period.label}</b>
      <br />
      est. {usd(period.cost, period.costPartial)} · {period.messages} msgs
      <br />
      fresh {tokens(freshTokens(period.usage))} · cache {tokens(cacheTokens(period.usage))}
    </>
  );
}

/** A project in a narrow column: the folder first, since the start of the path is the same for most rows. */
function ProjectName({ path }: { path: string }): ReactNode {
  const [folder, parent] = splitProject(path);
  return (
    <>
      {folder}
      {parent && <span className="ml-1.5 text-muted">{parent}</span>}
    </>
  );
}

function GroupTable({ title, groups, metric, now, name, path, agent }: { title: string; groups: Group[]; metric: Metric; now: number; name: (value: string) => string; path?: boolean; agent?: boolean }): ReactNode {
  const ranked = rankGroups(groups, metric);
  return (
    <Panel title={title} meta={`${groups.length}`}>
      {groups.length === 0 ? (
        <p className="text-muted">Nothing in this range</p>
      ) : (
        <div className="max-h-[260px] min-w-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          <table className="w-full table-fixed border-collapse text-[11px] tabular-nums">
            <thead className={HEAD}>
              <tr>
                <th className={cx(CELL, TH)}>NAME</th>
                <th className={cx(CELL, TH, 'w-[16%]')} title={`Share of ${METRICS.find((item) => item.id === metric)?.label.toLowerCase()}`}>SHARE</th>
                <th className={cx(CELL, TH, 'w-[9ch] text-right')} title="Input + output tokens">FRESH</th>
                <th className={cx(CELL, TH, 'w-[9ch] text-right')} title="Cache read + write tokens">CACHE</th>
                <th className={cx(CELL, TH, 'w-[12ch] text-right')} title={ESTIMATE_NOTE}>EST. COST</th>
                <th className={cx(CELL, TH, 'w-[9ch] text-right')}>LAST</th>
              </tr>
            </thead>
            <tbody>
              {ranked.map(({ item, share }) => (
                <tr key={item.name} className="border-b border-line/40">
                  <td className={CELL} title={agent ? name(item.name) : item.name}>
                    {path ? (
                      <ProjectName path={name(item.name)} />
                    ) : agent ? (
                      <span className="flex min-w-0 items-center gap-1.5">
                        <AgentGlyph agent={item.name} />
                        <span className="truncate">{name(item.name)}</span>
                      </span>
                    ) : (
                      name(item.name)
                    )}
                  </td>
                  <td className="px-1.5" title={`${share.toFixed(1)}%`}>
                    <Bar value={share} />
                  </td>
                  <td className={cx(CELL, 'text-right')} title={usageTitle(item.usage)}>{tokens(freshTokens(item.usage))}</td>
                  <td className={cx(CELL, 'text-right')} title={usageTitle(item.usage)}>{tokens(cacheTokens(item.usage))}</td>
                  <td className={cx(CELL, 'text-right')} title={item.cost === null ? NO_COST : undefined}>{usd(item.cost, item.costPartial)}</td>
                  <td className={cx(CELL, 'text-right text-muted')} title={`last active ${clockTime(item.lastAt)}`}>{item.lastAt ? since(item.lastAt, now) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Panel>
  );
}
