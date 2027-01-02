'use client';

import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { agentLabel } from '@/lib/agents';
import { NO_COST, clockTime, dayTime, resumeTitle, shortModel, shortPath, since, tokens, totalTokens, usd } from '@/lib/format';
import { getLayout, updateLayout } from '@/lib/layout';
import type { LimitLine } from '@/lib/notify';
import type { Usage } from '@/lib/types';
import {
  activeFilters, toggleFilter, type FilterKind, type UsageFilters,
  ESTIMATE_NOTE, METRICS, changeText, rangeDays, PRESETS, WEEKDAYS, allowedGroups, blockState, buildQuery, cacheHitRatio, cacheTokens, folderName, formatMetric, freshTokens, splitProject,
  heatmapPeak, hourLabels, hourMinute, localDay, parseDay, passFinished, pollDelay, presetRange, progressFraction, progressLabel, rankGroups, seriesAxis,
  seriesPeak, seriesStacks, shortId, topSessions, validateRange,
  type AgentBlock, type ExportFormat, type Group, type GroupBy, type Metric, type Preset, type StackPart, type Totals, type UsageApi, type UsageOverview,
  type UsageProgress, type UsageReport,
} from '@/lib/usage';
import { BarChart, Heatmap } from './charts';
import { AgentGlyph } from './icons';
import { Bar, Panel, Segmented, Skeleton, SkeletonRows, button, caption, cx, dataCell, dataHead, dataRow, dataTable, fieldInput } from './ui';

const HERO = 'panel min-w-0 px-4 pt-3 pb-3.5';
/** The hero figure of a tile: the largest size, light, in the mono. */
const HERO_VALUE = 'num truncate text-2xl font-light';
const CELL = dataCell;
const HEAD = 'sticky top-0 z-1 bg-panel';
const TH = dataHead;
const PART_FILL: Record<StackPart, string> = { cost: 'bg-data', fresh: 'bg-data', cache: 'bg-data/40' };
const GROUP_LABEL: Record<GroupBy, string> = { day: 'Day', week: 'Week', month: 'Month' };
/** Columns a breakdown table drops when its panel is narrow, so the name keeps its room. */
const NARROW = '@max-[470px]:hidden';
const RELOAD_WHILE_INDEXING_MS = 10_000;
const FILTER_LABEL: Record<FilterKind, string> = { agent: 'Agent', project: 'Project', model: 'Model' };
const FILTER_NAME: Record<FilterKind, (name: string) => string> = { agent: agentLabel, project: folderName, model: shortModel };

interface Props {
  api: UsageApi;
  /** The plan limits the CLIs last reported. */
  limits: LimitLine[];
  onToast: (toast: { ok: boolean; message: string }) => void;
  onCopy: (text: string, label: string) => void;
}

export function UsageView({ api, limits, onToast, onCopy }: Props) {
  const [today, setToday] = useState(() => localDay(new Date()));
  const [now, setNow] = useState(() => Date.now());
  const [preset, setPreset] = useState<Preset>(() => getLayout().usagePreset);
  const [draft, setDraft] = useState(() => presetRange(getLayout().usagePreset, new Date()));
  const [custom, setCustom] = useState(draft);
  const [group, setGroupState] = useState<GroupBy>(() => getLayout().usageGroup);
  const [metric, setMetricState] = useState<Metric>(() => getLayout().usageMetric);
  const [filters, setFilters] = useState<UsageFilters>({});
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
  const query = useMemo(() => ({ from, to, group: appliedGroup, ...filters }), [from, to, appliedGroup, filters]);
  const pick = (kind: FilterKind, name: string) => setFilters((current) => toggleFilter(current, kind, name));
  const setGroup = (next: GroupBy) => {
    setGroupState(next);
    updateLayout({ usageGroup: next });
  };
  const setMetric = (next: Metric) => {
    setMetricState(next);
    updateLayout({ usageMetric: next });
  };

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
    if (next !== 'custom') updateLayout({ usagePreset: next });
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
        <Segmented label="Range" items={PRESETS.map((item) => ({ value: item.id, label: item.label }))} value={preset} onChange={pickPreset} />
        {preset === 'custom' && (
          <div className="flex items-center gap-1.5 text-xs">
            <input type="date" className={cx(fieldInput, 'num')} aria-label="From" max={today} value={draft.from} onChange={(event) => editDraft({ from: event.target.value })} />
            <span className="text-muted">–</span>
            <input type="date" className={cx(fieldInput, 'num')} aria-label="To" max={today} value={draft.to} onChange={(event) => editDraft({ to: event.target.value })} />
            {draftError && <span className="text-2xs text-red" role="alert">{draftError}</span>}
          </div>
        )}
        {groups.length > 1 && (
          <div className="flex items-center gap-2">
            <span className={caption}>Group</span>
            <Segmented label="Group by" items={groups.map((item) => ({ value: item, label: GROUP_LABEL[item] }))} value={appliedGroup} onChange={setGroup} />
          </div>
        )}
        <div className="relative ml-auto flex items-center gap-1.5" ref={exportRef} onKeyDown={(event) => event.key === 'Escape' && setExportOpen(false)}>
          <button className={button()} onClick={() => void refresh()} title="Ask the indexer to read new transcript data now">Refresh</button>
          <button className={button(exportOpen ? 'primary' : 'secondary')} aria-haspopup="menu" aria-expanded={exportOpen} onClick={() => setExportOpen((open) => !open)} disabled={!report}>
            Export
          </button>
          {exportOpen && (
            <div className="pop absolute top-full right-0 z-10 mt-1.5 grid animate-rise grid-cols-[auto_auto_auto] items-center gap-1.5 rounded-md p-2.5" role="menu">
              {(['csv', 'json'] as const).map((format) => [
                <span key={`${format}-label`} className={cx(caption, 'pr-1')}>{format.toUpperCase()}</span>,
                <button key={`${format}-save`} role="menuitem" className={button('ghost')} onClick={() => exportAs(format, 'save')} title={`Save the ${from} – ${to} report as ${format.toUpperCase()}`}>Save…</button>,
                <button key={`${format}-copy`} role="menuitem" className={button('ghost')} onClick={() => exportAs(format, 'copy')} title={`Copy the ${from} – ${to} report as ${format.toUpperCase()}`}>Copy</button>,
              ])}
            </div>
          )}
        </div>
      </div>

      {activeFilters(filters).length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filters">
          <span className={cx(caption, 'pr-1')}>Only</span>
          {activeFilters(filters).map(({ kind, name }) => (
            <button key={kind} className={button('primary', 'sm')} onClick={() => pick(kind, name)} title={`Remove the ${FILTER_LABEL[kind].toLowerCase()} filter: ${kind === 'agent' ? agentLabel(name) : name}`}>
              <span className="text-phosphor/70">{FILTER_LABEL[kind]}</span>
              <span className="max-w-[240px] truncate">{FILTER_NAME[kind](name)}</span>
              <span aria-hidden="true">×</span>
            </button>
          ))}
          <button className={button('ghost', 'sm')} onClick={() => setFilters({})}>Clear</button>
          <span className="text-2xs text-muted">The totals tiles still count everything; the chart, tables and export follow the filters.</span>
        </div>
      )}

      {progress?.running && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md bg-amber/8 px-3.5 py-2 inset-ring inset-ring-amber/25" role="status">
          <span className="text-xs font-medium text-amber tabular-nums">{progressLabel(progress)}</span>
          <Bar value={progressFraction(progress) * 100} tone="warn" className="min-w-[80px] flex-1" />
          <span className="text-2xs text-muted">Numbers are partial until indexing finishes</span>
        </div>
      )}
      {progress?.error && <p className="text-xs text-red">Indexer error: {progress.error}</p>}
      {error && report && (
        <p className="flex items-center gap-3 text-xs text-red" role="alert">
          {error}
          <button className={button('danger', 'sm')} onClick={retry}>Retry</button>
        </p>
      )}

      {!report && error ? (
        <Panel title="Usage">
          <p className="text-red" role="alert">{error}</p>
          <button className={cx(button('danger'), 'mt-3')} onClick={retry}>Retry</button>
        </Panel>
      ) : !report || !overview ? (
        <div className="grid gap-3" role="status" aria-label="Loading usage">
          <div className="grid grid-cols-4 gap-3 max-[1100px]:grid-cols-2">
            {[0, 1, 2, 3].map((tile) => (
              <div key={tile} className={cx(HERO, 'grid gap-3')}>
                <Skeleton className="h-3 w-20" />
                <Skeleton className="h-8 w-32" />
                <Skeleton className="h-3 w-[70%]" />
              </div>
            ))}
          </div>
          <Panel>
            <Skeleton className="mb-4 h-4 w-40" />
            <Skeleton className="h-[150px] w-full rounded-md" />
          </Panel>
          <Panel><SkeletonRows rows={5} label="Loading usage" /></Panel>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-4 gap-3 max-[1100px]:grid-cols-2">
            <TotalsTile label="Today" totals={overview.today} partial={partial} />
            <TotalsTile label="Last 7 days" totals={overview.week} partial={partial} />
            <TotalsTile label="Last 30 days" totals={overview.month} partial={partial} />
            {limits.length === 0 && overview.blocks.length < 2 ? (
              <BlockTile block={overview.blocks[0] ?? null} now={now} partial={partial} />
            ) : (
              <LimitsTile limits={limits} blocks={overview.blocks} now={now} partial={partial} />
            )}
          </div>

          <Panel
            title={`Usage by ${GROUP_LABEL[report.group].toLowerCase()}`}
            meta={`${report.from} – ${report.to} · est. ${usd(report.total.cost, report.total.costPartial)} · ${report.total.messages} msgs${partial ? ' · partial' : ''}${loading ? ' · loading…' : ''}`}
          >
            <div className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-1.5">
              <Segmented label="Metric" items={METRICS.map((item) => ({ value: item.id, label: item.label }))} value={metric} onChange={setMetric} />
              {metric === 'all' && (
                <span className="flex items-center gap-3 text-2xs text-muted">
                  <Swatch className={PART_FILL.fresh} label="Fresh (input + output)" />
                  <Swatch className={PART_FILL.cache} label="Cache (read + write)" />
                </span>
              )}
              <span
                className="ml-auto min-w-0 truncate text-xs text-muted tabular-nums"
                title={`${report.previous.from} – ${report.previous.to}, the same number of days before, with the same filters: est. ${usd(report.previous.total.cost, report.previous.total.costPartial)} · ${tokens(totalTokens(report.previous.total.usage))} tokens. ${ESTIMATE_NOTE}`}
              >
                vs the {rangeDays(report.from, report.to) === 1 ? 'day' : `${rangeDays(report.from, report.to)} days`} before: est. cost <b className="font-medium text-fg">{changeText(report.previous.costChange)}</b> · tokens <b className="font-medium text-fg">{changeText(report.previous.tokenChange)}</b>
              </span>
            </div>
            {empty ? (
              <p className="py-10 text-center text-sm text-muted">{partial ? 'No usage indexed in this range yet' : activeFilters(filters).length > 0 ? 'No usage in this range for these filters' : 'No usage in this range'}</p>
            ) : (
              <BarChart
                stacks={seriesStacks(report.series, metric).map((stack) => ({ values: stack.values, className: PART_FILL[stack.part] }))}
                tip={(index) => <PeriodTip period={report.series[index]} />}
                ariaLabel={`${METRICS.find((item) => item.id === metric)?.label ?? ''} by ${report.group}, ${report.from} to ${report.to}. ${seriesPeak(report.series, metric)}`}
                height={168}
                peak={(top) => formatMetric(top, metric)}
                axis={seriesAxis(report.series)}
              />
            )}
          </Panel>

          {!empty && (
            <>
              <div className="grid grid-cols-3 gap-3 max-[1300px]:grid-cols-1">
                <GroupTable title="By project" groups={report.projects} metric={metric} now={now} name={shortPath} path active={filters.project} onPick={(name) => pick('project', name)} />
                <GroupTable title="By model" groups={report.models} metric={metric} now={now} name={shortModel} active={filters.model} onPick={(name) => pick('model', name)} />
                <GroupTable title="By CLI" groups={report.sources} metric={metric} now={now} name={agentLabel} agent active={filters.agent} onPick={(name) => pick('agent', name)} />
              </div>

              <div className="grid grid-cols-[3fr_2fr] gap-3 max-[1300px]:grid-cols-1">
                <Panel title="Top sessions by cost" meta={`${report.sessions.length} of ${report.sessionCount}`}>
                  <div className="max-h-[300px] min-w-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
                    <table className={dataTable}>
                      <thead className={HEAD}>
                        <tr>
                          <th className={cx(CELL, TH, 'w-[30px]')}><span className="sr-only">Agent</span></th>
                          <th className={cx(CELL, TH)}>Project</th>
                          <th className={cx(CELL, TH, 'w-[76px]')}>Session</th>
                          <th className={cx(CELL, TH, 'w-[84px] text-right')} title={ESTIMATE_NOTE}>Est. cost</th>
                          <th className={cx(CELL, TH, 'w-[68px] text-right')}>Tokens</th>
                          <th className={cx(CELL, TH, 'w-[56px] text-right')}>Msgs</th>
                          <th className={cx(CELL, TH, 'w-[136px]')}>Time</th>
                          <th className={cx(CELL, TH, 'w-[104px]')}><span className="sr-only">Actions</span></th>
                        </tr>
                      </thead>
                      <tbody>
                        {topSessions(report.sessions, report.sessions.length).map((session) => (
                          <tr key={`${session.agent}:${session.sessionId}`} className={dataRow}>
                            <td className="px-1.5 leading-none"><AgentGlyph agent={session.agent} /></td>
                            <td className={CELL} title={`${agentLabel(session.agent)} · ${session.project}`}>{folderName(session.project)}</td>
                            <td className={cx(CELL, 'font-mono text-muted')} title={session.sessionId}>{shortId(session.sessionId)}</td>
                            <td className={cx(CELL, 'text-right')} title={session.cost === null ? NO_COST : undefined}>{usd(session.cost, session.costPartial)}</td>
                            <td className={cx(CELL, 'text-right')} title={usageTitle(session.usage)}>{tokens(freshTokens(session.usage) + cacheTokens(session.usage))}</td>
                            <td className={cx(CELL, 'text-right')}>{session.messages}</td>
                            <td className={cx(CELL, 'font-mono text-muted')} title={`${clockTime(session.firstAt)} – ${clockTime(session.lastAt)}`}>
                              {localDay(new Date(session.firstAt)).slice(5)} {hourMinute(session.firstAt)}–{hourMinute(session.lastAt)}
                            </td>
                            <td className="px-1.5 py-0.5 text-right">
                              <button
                                className={button('ghost', 'sm')}
                                disabled={!session.resumeCommand}
                                onClick={() => session.resumeCommand && onCopy(session.resumeCommand, 'Resume command')}
                                title={resumeTitle(agentLabel(session.agent), session.resumeCommand)}
                                aria-label={`Copy resume command for session ${shortId(session.sessionId)}`}
                              >
                                Copy resume
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </Panel>

                <Panel title="Weekday × hour" meta={metric === 'cost' ? 'est. cost' : 'tokens'} className="flex flex-col">
                  <Heatmap
                    rows={metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens}
                    rowLabels={WEEKDAYS}
                    columnLabels={hourLabels()}
                    tip={(row, column, value) => `${WEEKDAYS[row]} ${String(column).padStart(2, '0')}:00 · ${metric === 'cost' ? `est. ${usd(value)}` : `${tokens(value)} tokens`}`}
                    ariaLabel={`Usage by weekday and hour, ${report.from} to ${report.to}. ${heatmapPeak(metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens, metric)}`}
                  />
                  <p className="mt-2 text-2xs text-muted">{heatmapPeak(metric === 'cost' ? report.heatmap.cost : report.heatmap.tokens, metric)} · local time</p>
                </Panel>
              </div>
            </>
          )}

          <p className="pb-1 text-2xs text-muted">
            Est. = {ESTIMATE_NOTE}. Fresh = input + output tokens; cache = cache reads + writes.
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
      <i className={cx('inline-block size-2 rounded-full', className)} />
      {label}
    </span>
  );
}

function PartialTag({ show }: { show: boolean }) {
  return show ? <span className="rounded-sm bg-amber/12 px-1.5 text-2xs font-medium text-amber" title="Indexing is still running; this number will grow">Partial</span> : null;
}

function TileValue({ cost, partial }: { cost: number | null; partial: boolean }) {
  return (
    <p className={cx(HERO_VALUE, 'mt-1 text-fg')}>
      {usd(cost, partial)}
      <span className="ml-2 font-sans text-xs font-normal text-muted">est.</span>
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
      <dl className="mt-2 grid grid-cols-[auto_1fr] items-baseline gap-x-3 gap-y-0.5 text-xs">
        <dt className={caption}>Fresh</dt>
        <dd className="num truncate">{tokens(freshTokens(totals.usage))}</dd>
        <dt className={caption}>Cache</dt>
        <dd className="num truncate">
          {tokens(cacheTokens(totals.usage))}
          {ratio !== null && <span className="text-muted"> · {Math.round(ratio * 100)}% hit</span>}
        </dd>
        <dt className={caption}>Msgs</dt>
        <dd className="num truncate">{totals.messages}</dd>
      </dl>
    </div>
  );
}

const LEVEL_TEXT = { ok: '', warn: 'text-amber', crit: 'text-red' } as const;
/** Blocks shown in the tile; the rest is in its tooltip. */
const MAX_BLOCKS = 3;

/** One line of the limits tile: what it is and its number, a bar, and when it ends. */
function LimitRow({ name, value, valueClass, bar, note, title }: { name: string; value: string; valueClass?: string; bar: ReactNode; note: string; title: string }) {
  return (
    <li className="min-w-0" title={title}>
      <p className="flex items-baseline justify-between gap-2 text-xs">
        <span className="min-w-0 truncate text-soft">{name}</span>
        <span className={cx('num shrink-0 text-sm', valueClass)}>{value}</span>
      </p>
      {bar}
      <p className="mt-0.5 truncate text-2xs text-muted tabular-nums">{note}</p>
    </li>
  );
}

/** What each CLI has left: the limits a CLI reports itself, then the estimated 5-hour block of every CLI in use. */
function LimitsTile({ limits, blocks, now, partial }: { limits: LimitLine[]; blocks: AgentBlock[]; now: number; partial: boolean }) {
  const active = blocks.filter((block) => blockState(block, now).active);
  const hidden = active.slice(MAX_BLOCKS);
  return (
    <div className={HERO}>
      <p className="flex items-baseline justify-between gap-2">
        <span className={caption}>Limits and 5-hour blocks</span>
        <PartialTag show={partial} />
      </p>
      <ul className="mt-1.5 grid gap-2">
        {limits.map((line) => (
          <LimitRow
            key={`${line.agent}:${line.id}:${line.slot}`}
            name={line.label}
            value={line.usedPercent === null ? '—' : `${Math.round(line.usedPercent)}%`}
            valueClass={LEVEL_TEXT[line.level]}
            bar={<Bar value={line.usedPercent ?? 0} tone={line.level} className="mt-1" />}
            note={line.usedPercent === null ? 'reset since the last report' : line.resetsAt === null ? 'used' : `used · resets ${dayTime(line.resetsAt)}`}
            title={`${line.text}\nReported by ${agentLabel(line.agent)} ${since(line.reportedAt, now)} ago. It changes only when ${agentLabel(line.agent)} answers.`}
          />
        ))}
        {active.slice(0, MAX_BLOCKS).map((block) => {
          const state = blockState(block, now);
          return (
            <LimitRow
              key={block.agent}
              name={`${agentLabel(block.agent)} 5-hour block`}
              value={`est. ${usd(block.cost, block.costPartial)}`}
              bar={<Bar value={state.fraction * 100} className="mt-1" />}
              note={`${state.range}${block.burnPerHour === null ? '' : ` · ${usd(block.burnPerHour, block.costPartial)}/h`} · ${state.left} left`}
              title={`A 5-hour window that starts with the CLI's first message after its previous window ended; the bar is the time that passed.\nProjected est. ${usd(block.projected, block.costPartial)} at its end.\n${ESTIMATE_NOTE}`}
            />
          );
        })}
      </ul>
      {active.length === 0 && <p className="mt-2 text-xs text-muted">No active 5-hour block</p>}
      {hidden.length > 0 && <p className="mt-1.5 text-2xs text-muted" title={hidden.map((block) => `${agentLabel(block.agent)}: est. ${usd(block.cost, block.costPartial)}`).join('\n')}>+{hidden.length} more</p>}
    </div>
  );
}

function BlockTile({ block, now, partial }: { block: AgentBlock | null; now: number; partial: boolean }) {
  const state = blockState(block, now);
  return (
    <div className={HERO} title={`A 5-hour window that starts with the first message after the previous window ended.\n${ESTIMATE_NOTE}`}>
      <p className="flex items-baseline justify-between gap-2">
        <span className={caption}>{block ? `${agentLabel(block.agent)} 5-hour block` : 'Current 5-hour block'}</span>
        <PartialTag show={partial} />
      </p>
      {block && state.active ? (
        <>
          <TileValue cost={block.cost} partial={block.costPartial} />
          <p className="num mt-2 flex items-center gap-2 text-xs text-muted">
            <span className="shrink-0">{state.range}</span>
            <Bar value={state.fraction * 100} className="min-w-[30px] flex-1" />
            <span className="shrink-0" title={`${state.elapsed} elapsed`}>{state.left} left</span>
          </p>
          <dl className="mt-1 grid grid-cols-[auto_1fr] items-baseline gap-x-3 gap-y-0.5 text-xs">
            <dt className={caption}>Burn</dt>
            <dd className="num truncate">{block.burnPerHour === null ? '—' : `${usd(block.burnPerHour, block.costPartial)}/h`}</dd>
            <dt className={caption}>Projected</dt>
            <dd className="num truncate" title="Estimated cost at the end of the block if the current burn rate holds">{usd(block.projected, block.costPartial)}</dd>
          </dl>
        </>
      ) : (
        <>
          <p className={cx(HERO_VALUE, 'mt-1 text-muted')}>—</p>
          <p className="mt-2 text-xs text-muted">No active block</p>
        </>
      )}
    </div>
  );
}

function PeriodTip({ period }: { period: UsageReport['series'][number] | undefined }) {
  if (!period) return null;
  return (
    <>
      <b>{period.label}</b>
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
      {parent && <span className="ml-1.5 font-mono text-2xs text-muted">{parent}</span>}
    </>
  );
}

interface GroupTableProps {
  title: string;
  groups: Group[];
  metric: Metric;
  now: number;
  name: (value: string) => string;
  path?: boolean;
  agent?: boolean;
  /** The row the report is filtered to. */
  active?: string;
  onPick: (name: string) => void;
}

function GroupTable({ title, groups, metric, now, name, path, agent, active, onPick }: GroupTableProps): ReactNode {
  const ranked = rankGroups(groups, metric);
  return (
    <Panel title={title} meta={`${groups.length}`} className="@container">
      {groups.length === 0 ? (
        <p className="text-xs text-muted">Nothing in this range</p>
      ) : (
        <div className="max-h-[260px] min-w-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          <table className={dataTable}>
            <thead className={HEAD}>
              <tr>
                <th className={cx(CELL, TH)}>Name</th>
                <th className={cx(CELL, TH, 'w-[92px]')} title={`Share of ${METRICS.find((item) => item.id === metric)?.label.toLowerCase()}`}>{metric === 'cost' ? 'Cost' : 'Token'} share</th>
                <th className={cx(CELL, TH, 'w-[64px] text-right')} title="Input + output tokens">Fresh</th>
                <th className={cx(CELL, TH, NARROW, 'w-[68px] text-right')} title="Cache read + write tokens">Cache</th>
                <th className={cx(CELL, TH, 'w-[84px] text-right')} title={ESTIMATE_NOTE}>Est. cost</th>
                <th className={cx(CELL, TH, NARROW, 'w-[72px] text-right')}>Last</th>
              </tr>
            </thead>
            <tbody>
              {ranked.map(({ item, share }) => (
                <tr key={item.name} className={cx(dataRow, active === item.name && 'bg-phosphor/10')}>
                  <td className="truncate leading-[26px]">
                    <button
                      type="button"
                      className="block w-full min-w-0 cursor-pointer truncate px-1.5 text-left hover:text-phosphor focus-visible:text-phosphor"
                      aria-pressed={active === item.name}
                      onClick={() => onPick(item.name)}
                      title={`${active === item.name ? 'Show everything again' : 'Show only'} ${agent ? name(item.name) : item.name}`}
                    >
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
                    </button>
                  </td>
                  <td className="px-1.5" title={`${share.toFixed(1)}%`}>
                    <Bar value={share} />
                  </td>
                  <td className={cx(CELL, 'text-right')} title={usageTitle(item.usage)}>{tokens(freshTokens(item.usage))}</td>
                  <td className={cx(CELL, NARROW, 'text-right')} title={usageTitle(item.usage)}>{tokens(cacheTokens(item.usage))}</td>
                  <td className={cx(CELL, 'text-right')} title={item.cost === null ? NO_COST : undefined}>{usd(item.cost, item.costPartial)}</td>
                  <td className={cx(CELL, NARROW, 'text-right text-muted')} title={`last active ${clockTime(item.lastAt)}`}>{item.lastAt ? since(item.lastAt, now) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Panel>
  );
}
