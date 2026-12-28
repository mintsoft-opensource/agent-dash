'use client';

import type { ReactNode } from 'react';
import { cacheHitRatio, countNames, cumulative, modeLabel, percentOf, recap, shareOfToday, subagentName, subagentTotals, tokenKinds, tokenRows, turnView } from '@/lib/detail';
import { agentLabel } from '@/lib/agents';
import { NO_CACHE_WRITE, NO_COST, clockTime, duration, priceCell, priceModel, relativeTo, sentence, shortModel, shortPath, since, tokens, totalTokens, usd } from '@/lib/format';
import { ENDED, contextGauge, quietText, sessionLabel, sessionLamp } from '@/lib/sessions';
import { LOAD_TEXT, bytes, loadLevel, peak, sessionSeries, shareOfLoad, type SystemSample } from '@/lib/system';
import type { Span } from '@/lib/tape';
import type { ActivityBucket, Session, SessionDetailData, SessionStats, SubagentState } from '@/lib/types';
import { BarChart, LineChart, Spark } from './charts';
import { MiddleEllipsis } from './MiddleEllipsis';
import { STATUS_TEXT } from './status';
import { Timeline } from './Timeline';
import { TurnTape } from './TurnTape';
import { Meter, Pill, Section, SkeletonRows, button, caption, cx, dataCell, dataHead, dataRow, dataTable } from './ui';

export const ESTIMATE = 'Estimate at API prices; subscription plans are billed differently';

const STATE_TEXT: Record<SubagentState, string> = { running: 'text-work', finished: 'text-muted', unknown: 'text-muted' };
const STATE_LABEL: Record<SubagentState, string> = { running: 'running', finished: 'finished', unknown: '—' };
const GRID = 'grid shrink-0 content-start gap-3';
const TILE = 'card min-w-0 px-3.5 pt-2.5 pb-3';
/** A hero figure: large, light, in the mono. */
const TILE_VALUE = 'num truncate text-xl font-light';
const TILE_NOTE = 'truncate text-2xs text-muted tabular-nums';
const TABLE = dataTable;
const CELL = dataCell;
const HEAD = dataHead;
const ROW = 'py-1';
const hhmm = (at: number) => new Date(at).toTimeString().slice(0, 5);
const clock = (at: number | null) => (at ? new Date(at).toTimeString().slice(0, 8) : '—');
const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? '' : 's'}`;

/** What a tab says while it has nothing to draw: loading, empty, or switched off. */
function Note({ children }: { children: ReactNode }) {
  return <p className="shrink-0 text-xs text-muted" role="status">{children}</p>;
}

/** A tab that waits for the session to be read: placeholder rows while it loads, the reason when it failed. */
function Pending({ text, loading, rows = 4 }: { text: string; loading: boolean; rows?: number }) {
  return loading ? <SkeletonRows rows={rows} label={text} className="max-w-[420px] shrink-0" /> : <Note>{text}</Note>;
}

function Tile({ label, value, note, tone, title, children }: { label: string; value: ReactNode; note: ReactNode; tone?: string; title?: string; children?: ReactNode }) {
  return (
    <div className={TILE} title={title}>
      <p className={caption}>{label}</p>
      <p className={cx(TILE_VALUE, 'mt-0.5', tone ?? 'text-fg')}>{value}</p>
      {children}
      <p className={TILE_NOTE}>{note}</p>
    </div>
  );
}

/** First, middle and last time of the charted buckets; the last one is now unless the session is over. */
function chartAxis(activity: ActivityBucket[], over: boolean): ReactNode[] | undefined {
  return activity.length > 1 ? [hhmm(activity[0].at), hhmm(activity[Math.floor(activity.length / 2)].at), over ? hhmm(activity[activity.length - 1].at) : 'now'] : undefined;
}

interface TabProps {
  data: SessionDetailData | null;
  /** Said instead of the numbers until the session has been read. */
  pending: string;
  /** Still reading, as opposed to failed. */
  loading: boolean;
}

function TurnCard({ session, stats, now }: { session: Session; stats: SessionStats; now: number }) {
  const turn = stats.turn;
  const view = turnView(session.status, turn, now);
  if (view.state === 'none') return <Note>No prompt yet.</Note>;
  const last = turn.lastTool;
  const times = stats.turns;
  return (
    <>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] items-baseline gap-x-3 gap-y-1.5 text-xs tabular-nums">
        <dt className={caption}>State</dt>
        <dd className="min-w-0 truncate">
          {view.state === 'running' && (
            <>
              <span className="text-work">running</span>
              {view.elapsedMs !== null && ` ${duration(view.elapsedMs / 1000)}`} <span className="text-muted">· started {clock(turn.startedAt)}</span>
            </>
          )}
          {view.state === 'finished' && (
            <>
              finished in {duration((view.elapsedMs ?? 0) / 1000)} <span className="text-muted">· {clock(turn.finishedAt)}</span>
            </>
          )}
          {view.state === 'stopped' && (
            <span title="No duration was recorded for this turn: it was interrupted, or the record is not written yet">
              stopped <span className="text-muted">· started {clock(turn.startedAt)}</span>
            </span>
          )}
        </dd>
        <dt className={caption}>Running</dt>
        <dd className={cx('min-w-0 truncate', view.running.length ? 'text-work' : 'text-muted')} title="Tool calls of this turn that have no result yet">
          {view.running.length ? countNames(view.running) : view.state === 'running' ? 'no tool right now' : '—'}
        </dd>
        <dt className={caption}>Last tool</dt>
        <dd className="flex min-w-0 items-baseline gap-2">
          {last ? (
            <>
              <span className={cx('shrink-0 font-medium', last.failed ? 'text-red' : 'text-fg')}>{last.name}</span>
              {last.target ? <MiddleEllipsis text={last.target} className="min-w-0 flex-1 text-muted" /> : <span className="flex-1" />}
              <span className={cx('shrink-0', last.failed ? 'text-red' : 'text-muted')}>{last.failed ? 'failed · ' : ''}{clock(last.at)}</span>
            </>
          ) : (
            <span className="text-muted">no tool call in this turn</span>
          )}
        </dd>
        <dt className={caption}>Calls</dt>
        <dd className="min-w-0 truncate">
          {turn.toolCalls} in this turn <span className="text-muted">· {stats.toolCalls} in the session</span>
        </dd>
      </dl>
      <p className="mt-2 truncate text-2xs text-muted tabular-nums">
        {times.timed > 0
          ? `average turn ${duration((times.averageMs ?? 0) / 1000)} · longest ${duration((times.longestMs ?? 0) / 1000)} · ${plural(times.timed, 'timed turn')}`
          : 'no turn has a recorded duration yet'}
      </p>
    </>
  );
}

export function ActivityTab({ session, now, spans, data, pending, loading }: TabProps & { session: Session; now: number; spans: Span[] }) {
  const { tone } = sessionLamp(session);
  const label = sessionLabel(session);
  const quiet = quietText(session, now);
  const over = session.status === ENDED;
  const summary = recap(session);
  const mode = modeLabel(session.permissionMode);
  const stats = data?.stats ?? null;
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
      <div className="grid shrink-0 grid-cols-2 gap-3 @max-[640px]:grid-cols-1">
        <Section title={over ? 'Ended' : 'Now'} meta={`${over ? 'last activity' : 'since'} ${clockTime(label.since)}`}>
          <p className="flex min-w-0 items-baseline gap-2">
            <b className={cx('truncate text-xl font-semibold', STATUS_TEXT[tone])}>{sentence(label.text)}</b>
            {over ? (
              <span className="shrink-0 text-xs text-muted"><span className="num">{since(session.statusSince, now)}</span> ago</span>
            ) : (
              <span className="shrink-0 text-xs text-muted">for <span className="num">{since(label.since, now)}</span></span>
            )}
          </p>
          {quiet && <p className="mt-1 text-xs text-soft">{quiet}</p>}
          {!over && (
            <>
              <TurnTape spans={spans} now={now} height={5} className="mt-2" />
              <p className="num mt-1 flex justify-between text-2xs text-muted" aria-hidden><span>60 min ago</span><span>now</span></p>
            </>
          )}
          <div className="mt-2 flex min-w-0 flex-wrap gap-1.5">
            <Pill label="Model">{shortModel(session.model)}</Pill>
            {mode && <Pill label="Mode" title={`Permission mode: ${session.permissionMode}`}>{mode}</Pill>}
            {session.effort && <Pill label="Effort" title="Reasoning effort of the latest reply">{session.effort}</Pill>}
            {session.branch && <Pill label="Branch">{session.branch}</Pill>}
          </div>
        </Section>
        <Section title={stats && stats.turn.number > 0 ? `Turn ${stats.turn.number}` : 'Turn'} meta={stats ? `${plural(stats.turns.turns, 'turn')} so far` : undefined}>
          {stats ? <TurnCard session={session} stats={stats} now={now} /> : <Pending text={pending} loading={loading} />}
        </Section>
      </div>

      {summary && (
        <p className="line-clamp-2 shrink-0 text-sm text-soft select-text" title={summary.text}>
          <span className={cx(caption, 'mr-2')}>{summary.label}</span>
          {summary.text}
        </p>
      )}
      <MiddleEllipsis
        text={`${shortPath(session.cwd)} · pid ${session.pid ?? '—'} · v${session.version ?? '?'} · started ${clockTime(session.startedAt)}`}
        className="shrink-0 text-2xs text-muted select-text"
      />

      <Section title="Timeline" meta={data ? `latest ${plural(data.timeline.length, 'event')}` : undefined} className="flex min-h-[280px] flex-1 flex-col">
        {data ? <Timeline sessionKey={session.key} events={data.timeline} /> : <Pending text={pending} loading={loading} rows={6} />}
      </Section>
    </div>
  );
}

export function TokensTab({ session, data, pending, loading }: TabProps & { session: Session }) {
  const stats = data?.stats ?? null;
  if (!stats) return <Pending text={pending} loading={loading} />;
  const kinds = tokenKinds(stats.usage);
  const all = totalTokens(stats.usage);
  const hit = cacheHitRatio(stats.usage);
  const activity = stats.activity;
  const context = stats.context;
  const axis = chartAxis(activity, session.status === ENDED);
  const minutes = Math.round(stats.bucketMs / 60_000);
  const gauge = contextGauge(session);
  const marks = context.flatMap((bucket, index) => (bucket.compactions > 0 ? [index] : []));
  return (
    <div className={cx(GRID, '@min-[760px]:grid-cols-2')}>
      <Section title="Token breakdown" meta={`${tokens(all)} tokens`}>
        <table className={TABLE}>
          <tbody>
            {kinds.map((kind) => (
              <tr key={kind.key} title={`${kind.label}: ${kind.tokens.toLocaleString('en-US')} tokens, ${kind.share.toFixed(1)}% of all`}>
                <td className={cx(ROW, 'w-[112px] truncate pr-2 text-muted')}>{kind.label}</td>
                <td className={ROW}><Meter value={kind.share} /></td>
                <td className={cx(ROW, 'w-[60px] text-right')}>{tokens(kind.tokens)}</td>
                <td className={cx(ROW, 'w-[44px] text-right text-muted')}>{Math.round(kind.share)}%</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="mt-1 truncate text-2xs text-muted" title="Cache reads divided by all prompt tokens (input, cache reads and cache writes)">
          Cache hit ratio <span className="num text-fg">{hit === null ? '—' : `${(hit * 100).toFixed(1)}%`}</span> of the prompt tokens
        </p>
      </Section>

      <Section title="By model" meta={`${stats.models.length} used`}>
        {stats.models.length === 0 ? (
          <Note>No reply read yet.</Note>
        ) : (
          <table className={TABLE}>
            <tbody>
              {stats.models.map((model) => {
                const share = percentOf(totalTokens(model.usage), all);
                return (
                  <tr key={model.model} title={`${model.model}: ${totalTokens(model.usage).toLocaleString('en-US')} tokens`}>
                    <td className={cx(ROW, 'w-[112px] truncate pr-2')}>{shortModel(model.model)}</td>
                    <td className={ROW}><Meter value={share} /></td>
                    <td className={cx(ROW, 'w-[60px] text-right')}>{tokens(totalTokens(model.usage))}</td>
                    <td className={cx(ROW, 'w-[44px] text-right text-muted')}>{Math.round(share)}%</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
        <p className="mt-1 truncate text-2xs text-muted">Main session and subagents together</p>
      </Section>

      <Section title="Tokens over time" meta={activity.length ? `per ${minutes} min` : undefined} className="@min-[760px]:col-span-2">
        {activity.length === 0 ? (
          <Note>No timed replies yet.</Note>
        ) : (
          <BarChart
            stacks={[{ values: activity.map((bucket) => bucket.tokens), className: 'bg-data' }]}
            height={104}
            peak={(top) => tokens(top)}
            axis={axis}
            ariaLabel={`Tokens per ${minutes} minutes since ${hhmm(activity[0].at)}; the busiest interval used ${tokens(Math.max(0, ...activity.map((bucket) => bucket.tokens)))}`}
            tip={(index) => (
              <>
                <b>{hhmm(activity[index].at)}–{hhmm(activity[index].at + stats.bucketMs)}</b>
                <br />
                {tokens(activity[index].tokens)} tokens · out {tokens(activity[index].output)} · est. {usd(activity[index].cost)}
              </>
            )}
          />
        )}
      </Section>

      <Section
        title="Context"
        meta={`${gauge ? `${tokens(gauge.tokens)} / ` : ''}${tokens(stats.contextWindow)} est. · ${plural(stats.compactionCount, 'compaction')}`}
        className="@min-[760px]:col-span-2"
      >
        {context.length < 2 ? (
          <Note>Needs two intervals of activity.</Note>
        ) : (
          <LineChart
            lines={[{ values: context.map((bucket) => bucket.peak), className: 'text-ice', area: true }]}
            height={104}
            max={stats.contextWindow}
            marks={marks}
            peak={(top) => `${tokens(top)} window`}
            axis={axis}
            ariaLabel={`Context size since ${hhmm(context[0].at)}, of a window of ${tokens(stats.contextWindow)}; ${plural(marks.length, 'interval')} with a compaction`}
            tip={(index) => (
              <>
                <b>{hhmm(context[index].at)}</b> · {tokens(context[index].peak)} · {Math.round(percentOf(context[index].peak, stats.contextWindow))}% of the window
                {context[index].compactions > 0 && (
                  <>
                    <br />
                    compacted here, {tokens(context[index].tokens)} after
                  </>
                )}
              </>
            )}
          />
        )}
        {stats.compactionCount === 0 ? (
          <p className="mt-1.5 text-2xs text-muted">No compaction so far. Sizes are estimates from the usage each reply reports.</p>
        ) : (
          <ul className="mt-2 grid gap-0.5 text-xs tabular-nums">
            {[...stats.compactions].reverse().map((item, index) => (
              <li key={index} className="grid grid-cols-[8ch_minmax(0,1fr)] gap-2">
                <span className="num text-muted">{clock(item.at)}</span>
                <span className="truncate">
                  compacted {item.before === null ? '?' : tokens(item.before)} → {item.after === null ? '?' : tokens(item.after)}
                </span>
              </li>
            ))}
            {stats.compactionCount > stats.compactions.length && <li className="text-muted">and {stats.compactionCount - stats.compactions.length} earlier</li>}
          </ul>
        )}
      </Section>
    </div>
  );
}

export function CostTab({ over, data, pending, loading, todayCost, onShowPrices }: TabProps & { over: boolean; todayCost: number | null; onShowPrices: () => void }) {
  const stats = data?.stats ?? null;
  if (!stats) return <Pending text={pending} loading={loading} />;
  const rows = tokenRows(stats);
  const total = stats.cost.input + stats.cost.output + stats.cost.cacheRead + stats.cost.cacheWrite;
  const activity = stats.activity;
  const spent = cumulative(activity.map((bucket) => bucket.cost));
  const axis = chartAxis(activity, over);
  const pace = stats.pace;
  const share = shareOfToday(pace.today, todayCost);
  const priced = stats.models.filter((model) => model.price !== null);
  const unpriced = stats.models.filter((model) => model.price === null);
  return (
    <div className={GRID}>
      <div className="grid grid-cols-4 gap-3 @max-[760px]:grid-cols-2 @max-[360px]:grid-cols-1" title={ESTIMATE}>
        <Tile label="Est. cost" value={usd(total, stats.costPartial)} note="whole session, API prices" />
        <Tile label="Last hour" value={`${usd(pace.lastHour)}/h`} note="est., the latest 60 minutes" />
        <Tile label="While active" value={pace.perActiveHour === null ? '—' : `${usd(pace.perActiveHour)}/h`} note="est., per hour of activity" />
        <Tile
          label="Today"
          value={usd(pace.today)}
          note={share === null ? "est.; today's total is not read yet" : `est., ${share > 0 && share < 1 ? '<1' : Math.round(share)}% of today's ${usd(todayCost)}`}
        />
      </div>

      <div className="grid gap-3 @min-[760px]:grid-cols-2">
        <Section title="Est. cost by category" meta={`est. ${usd(total, stats.costPartial)}`}>
          <table className={TABLE}>
            <tbody>
              {rows.map((row) => (
                <tr key={row.key} title={`${row.label}: ${Math.round(row.costShare)}% of the estimated cost, ${Math.round(row.share)}% of the tokens`}>
                  <td className={cx(ROW, 'w-[96px] truncate pr-2 text-muted')}>{row.label}</td>
                  <td className={ROW}><Meter value={row.costShare} /></td>
                  <td className={cx(ROW, 'w-[66px] text-right')}>{usd(row.cost)}</td>
                  <td className={cx(ROW, 'w-[60px] text-right text-muted')}>{tokens(row.tokens)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="mt-1 truncate text-2xs text-muted">Cache writes of both lifetimes are one category</p>
        </Section>

        <Section title="Est. cost by model" meta={`${stats.models.length} used`}>
          {stats.models.length === 0 ? (
            <Note>No reply read yet.</Note>
          ) : (
            <table className={TABLE}>
              <tbody>
                {stats.models.map((model) => (
                  <tr key={model.model} title={model.cost === null ? `${model.model}: ${NO_COST}` : `${model.model}: ${ESTIMATE}`}>
                    <td className={cx(ROW, 'w-[96px] truncate pr-2')}>{shortModel(model.model)}</td>
                    <td className={ROW}><Meter value={percentOf(model.cost ?? 0, total)} /></td>
                    <td className={cx(ROW, 'w-[66px] text-right', model.cost === null && 'text-muted')}>{usd(model.cost)}</td>
                    <td className={cx(ROW, 'w-[60px] text-right text-muted')}>{tokens(totalTokens(model.usage))}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <p className="mt-1 truncate text-2xs text-muted">Main session and subagents together</p>
        </Section>
      </div>

      <Section title="Est. cost over time" meta={activity.length ? `est. ${usd(spent[spent.length - 1] ?? 0)} in view` : undefined}>
        {activity.length < 2 ? (
          <Note>Needs two intervals of activity.</Note>
        ) : (
          <LineChart
            lines={[{ values: spent, className: 'text-ice', area: true }]}
            height={104}
            peak={(top) => usd(top)}
            axis={axis}
            ariaLabel={`Estimated cost adding up since ${hhmm(activity[0].at)}: ${usd(spent[spent.length - 1])}`}
            tip={(index) => (
              <>
                <b>{hhmm(activity[index].at)}</b> · est. {usd(spent[index])} so far
                <br />+{usd(activity[index].cost)} in this interval
              </>
            )}
          />
        )}
      </Section>

      <Section title="Prices used" meta="US dollars per million tokens">
        {priced.length === 0 ? (
          <Note>No model with a known price yet.</Note>
        ) : (
          <table className={TABLE}>
            <thead>
              <tr>
                <th className={cx(CELL, HEAD)}>Model</th>
                <th className={cx(CELL, HEAD, 'w-[60px] text-right')}>In</th>
                <th className={cx(CELL, HEAD, 'w-[60px] text-right')}>Out</th>
                <th className={cx(CELL, HEAD, 'w-[96px] text-right')} title="Cache read">Cache read</th>
                <th className={cx(CELL, HEAD, 'w-[74px] text-right @max-[460px]:hidden')} title="Cache write, 5 minutes">Write 5m</th>
                <th className={cx(CELL, HEAD, 'w-[74px] text-right @max-[460px]:hidden')} title="Cache write, 1 hour">Write 1h</th>
              </tr>
            </thead>
            <tbody>
              {priced.map(({ model, price }) =>
                price ? (
                  <tr key={model} className={dataRow} title={model}>
                    <td className={cx(CELL, 'truncate font-mono')}>{priceModel(price)}{price.custom && <span className="ml-1.5 font-sans text-2xs text-muted" title="You set this price in Settings">edited</span>}</td>
                    <td className={cx(CELL, 'text-right')}>{priceCell(price.input)}</td>
                    <td className={cx(CELL, 'text-right')}>{priceCell(price.output)}</td>
                    <td className={cx(CELL, 'text-right')}>{priceCell(price.cacheRead)}</td>
                    <td className={cx(CELL, 'text-right @max-[460px]:hidden')} title={price.cacheWrite5m === null ? NO_CACHE_WRITE : undefined}>{priceCell(price.cacheWrite5m)}</td>
                    <td className={cx(CELL, 'text-right @max-[460px]:hidden')} title={price.cacheWrite1h === null ? NO_CACHE_WRITE : undefined}>{priceCell(price.cacheWrite1h)}</td>
                  </tr>
                ) : null,
              )}
            </tbody>
          </table>
        )}
        {unpriced.length > 0 && (
          <p className="mt-1.5 text-2xs text-muted">
            No price known for {unpriced.map((model) => shortModel(model.model)).join(', ')}: those tokens are not in the estimate.
          </p>
        )}
        <div className="mt-2 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1.5">
          <button className={button('secondary')} onClick={onShowPrices} title="Opens Settings at the price list every estimate uses">Full price table</button>
          <span className="min-w-0 text-2xs text-muted">Every amount here is an estimate at API prices; subscription plans are billed differently.</span>
        </div>
      </Section>
    </div>
  );
}

export function AgentsTab({ session, data, pending, loading }: TabProps & { session: Session }) {
  if (session.subagents === 0) return <Note>This session has not started a subagent.</Note>;
  if (!data) return <Pending text={pending} loading={loading} />;
  const subagents = data.subagents;
  if (subagents.length === 0) return <Pending text="Reading the subagent transcripts" loading />;
  const totals = subagentTotals(subagents);
  const wide = '@max-[620px]:hidden';
  const wider = '@max-[460px]:hidden';
  return (
    <div className={GRID}>
      <Section title={`Subagents ${session.subagents}`} meta={`${tokens(totalTokens(session.subagentUsage))} · est. ${usd(session.subagentCost, session.subagentCostPartial)}`}>
        <table className={TABLE}>
          <thead>
            <tr>
              <th className={cx(CELL, HEAD, 'w-[26%] @max-[460px]:w-auto')}>Type</th>
              <th className={cx(CELL, HEAD, wider)}>Description</th>
              <th className={cx(CELL, HEAD, 'w-[96px]', wide)}>Model</th>
              <th className={cx(CELL, HEAD, 'w-[74px] text-right')}>Tokens</th>
              <th className={cx(CELL, HEAD, 'w-[88px] text-right')} title={ESTIMATE}>Est. cost</th>
              <th className={cx(CELL, HEAD, 'w-[82px]')}>State</th>
            </tr>
          </thead>
          <tbody>
            {subagents.map((subagent) => (
              <tr key={subagent.id} className={dataRow}>
                <td className={cx(CELL, !subagent.agentType && 'text-muted')} title={subagent.agentType ? `${subagent.agentType}\n${subagent.description ?? ''}\n${subagent.id}` : `${subagent.id} (no meta.json)`}>{subagentName(subagent)}</td>
                <td className={cx(CELL, 'text-muted', wider)} title={subagent.description ?? undefined}>{subagent.description ?? '—'}</td>
                <td className={cx(CELL, 'text-muted', wide)} title={subagent.model ?? undefined}>{shortModel(subagent.model)}</td>
                <td className={cx(CELL, 'text-right')}>{tokens(totalTokens(subagent.usage))}</td>
                <td className={cx(CELL, 'text-right')} title={subagent.cost === null ? NO_COST : undefined}>{usd(subagent.cost, subagent.costPartial)}</td>
                <td className={cx(CELL, STATE_TEXT[subagent.state])} title={subagent.state === 'unknown' ? 'No finished flag and no activity for 10 minutes' : `last activity ${clockTime(subagent.lastActivity)}`}>{STATE_LABEL[subagent.state]}</td>
              </tr>
            ))}
          </tbody>
          <tfoot>
            <tr>
              <td className={cx(CELL, 'border-t border-line-strong font-medium text-soft')}>Total · {subagents.length}</td>
              <td className={cx(CELL, 'border-t border-line-strong text-work', wider)}>{totals.running ? `${totals.running} running` : ''}</td>
              <td className={cx('border-t border-line-strong', wide)} />
              <td className={cx(CELL, 'border-t border-line-strong text-right')}>{tokens(totals.tokens)}</td>
              <td className={cx(CELL, 'border-t border-line-strong text-right')}>{usd(totals.cost, totals.costPartial)}</td>
              <td className="border-t border-line-strong" />
            </tr>
          </tfoot>
        </table>
      </Section>
    </div>
  );
}

export function ToolsTab({ cwd, data, pending, loading }: TabProps & { cwd: string }) {
  const stats = data?.stats ?? null;
  if (!stats) return <Pending text={pending} loading={loading} />;
  const busiest = Math.max(1, ...stats.tools.map((tool) => tool.calls));
  return (
    <div className={cx(GRID, '@min-[760px]:grid-cols-2')}>
      <Section title="Tools" meta={`${plural(stats.tools.length, 'kind')} · ${plural(stats.toolCalls, 'call')} · ${stats.toolErrors} failed`}>
        {stats.tools.length === 0 ? (
          <Note>No tool call yet.</Note>
        ) : (
          <table className={TABLE}>
            <tbody>
              {stats.tools.map((tool) => (
                <tr key={tool.name} title={`${tool.name}: ${plural(tool.calls, 'call')}, ${tool.errors} failed`}>
                  <td className={cx(ROW, 'w-[40%] truncate pr-2')}>{tool.name}</td>
                  <td className={ROW}><Meter value={percentOf(tool.calls, busiest)} /></td>
                  <td className={cx(ROW, 'w-[44px] text-right')}>{tool.calls}</td>
                  <td className={cx(ROW, 'w-[60px] text-right', tool.errors > 0 ? 'text-red' : 'text-muted')}>{tool.errors > 0 ? `${tool.errors} err` : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>

      <Section title="Files touched" meta={stats.filesTotal ? `${plural(stats.filesTotal, 'file')} · ${plural(stats.edits, 'edit')}` : undefined}>
        {stats.files.length === 0 ? (
          <Note>No Edit or Write call yet.</Note>
        ) : (
          <ul className="text-xs">
            {stats.files.map((file) => (
              <li key={file.path} className="flex min-w-0 items-baseline gap-2 py-1">
                <MiddleEllipsis text={relativeTo(file.path, cwd)} title={file.path} className="min-w-0 flex-1 text-soft" />
                <span className="num shrink-0 text-muted">{file.edits}×</span>
              </li>
            ))}
            {stats.filesTotal > stats.files.length && <li className="py-1 text-muted">and {stats.filesTotal - stats.files.length} more</li>}
          </ul>
        )}
      </Section>

      <Section title="Failed calls" meta={`${stats.toolErrors} in all`} className="@min-[760px]:col-span-2">
        {stats.failures.length === 0 ? (
          <Note>{stats.toolErrors === 0 ? 'No tool call has failed.' : 'The failed calls are older than what is kept.'}</Note>
        ) : (
          <ul className="text-xs">
            {stats.failures.map((failure, index) => (
              <li key={index} className="grid grid-cols-[8ch_7ch_minmax(0,1fr)] items-baseline gap-2 py-1">
                <span className="num text-muted">{clock(failure.at)}</span>
                <span className="truncate text-muted tabular-nums">turn {failure.turn}</span>
                <MiddleEllipsis text={relativeTo(failure.text, cwd)} title={failure.text} className="text-red" />
              </li>
            ))}
          </ul>
        )}
        {stats.failures.length > 0 && stats.toolErrors > stats.failures.length && (
          <p className="mt-1 text-2xs text-muted">Newest first: the latest {stats.failures.length} of {stats.toolErrors}.</p>
        )}
      </Section>
    </div>
  );
}

export function SystemTab({ session, system }: { session: Session; system: SystemSample[] | null }) {
  if (session.status === ENDED) return <Note>This session has ended, so there is no process left to sample.</Note>;
  if (system === null) return <Note>System sampling is off. Turn it on in Settings, under General, to see this session&apos;s processes.</Note>;
  if (session.pid === null) return <Note>{agentLabel(session.agent)} runs this session without a process the app can see, so there is nothing to sample.</Note>;
  const series = sessionSeries(system, session.key);
  const latest = series.latest;
  const last = system[system.length - 1];
  if (!latest || !last) return <Note>{system.length < 2 ? 'Collecting the first samples…' : 'No process sample for this session yet.'}</Note>;
  const capacity = Math.max(2, series.cpu.length);
  const ofLoad = shareOfLoad(latest.cpu, last.cpu);
  return (
    <div className={GRID}>
      <div className="grid grid-cols-3 gap-3 @max-[640px]:grid-cols-1">
        <Tile
          label="CPU"
          value={`${latest.cpu.toFixed(1)}%`}
          tone={LOAD_TEXT[loadLevel(latest.cpu)]}
          note={`of the whole machine${ofLoad === null ? '' : ` · ${Math.round(ofLoad)}% of the CPU in use`}`}
          title="Summed over the session's process and its children"
        >
          <span className="my-1.5 block">
            <Spark values={series.cpu} capacity={capacity} max={Math.max(5, peak(series.cpu))} height={22} className="text-data" ariaLabel={`Session CPU over the last minutes, now ${latest.cpu.toFixed(1)}%`} />
          </span>
        </Tile>
        <Tile label="Memory" value={bytes(latest.memory)} note={`${latest.memoryShare.toFixed(1)}% of ${bytes(last.memoryTotal)}`} title="Resident memory, summed over the session's process and its children">
          <span className="my-1.5 block">
            <Spark values={series.memory} capacity={capacity} max={Math.max(1, peak(series.memory))} height={22} className="text-ice" ariaLabel={`Session memory over the last minutes, now ${bytes(latest.memory)}`} />
          </span>
        </Tile>
        <Tile label="Processes" value={latest.children + 1} note={`pid ${latest.pid} and ${latest.children} child process${latest.children === 1 ? '' : 'es'}`}>
          <p className={cx(TILE_NOTE, 'my-1.5')}>sampled {clock(last.at)} · every refresh</p>
        </Tile>
      </div>

      <Section title="Process tree" meta={`${latest.processes.length} of ${latest.children + 1} listed`}>
        {latest.processes.length === 0 ? (
          <Note>No process reading yet.</Note>
        ) : (
          <table className={TABLE}>
            <thead>
              <tr>
                <th className={cx(CELL, HEAD)}>Name</th>
                <th className={cx(CELL, HEAD, 'w-[66px] text-right')}>PID</th>
                <th className={cx(CELL, HEAD, 'w-[60px] text-right')}>CPU</th>
                <th className={cx(CELL, HEAD, 'w-[74px] text-right')}>Memory</th>
              </tr>
            </thead>
            <tbody>
              {latest.processes.map((process) => (
                <tr key={process.pid} className={dataRow}>
                  <td className={CELL} title={process.name}>
                    {process.name || '—'}
                    {process.pid === latest.pid && <span className="ml-2 rounded-sm bg-fg/6 px-1.5 py-px text-2xs text-muted">session</span>}
                  </td>
                  <td className={cx(CELL, 'text-right text-muted')}>{process.pid}</td>
                  <td className={cx(CELL, 'text-right', LOAD_TEXT[loadLevel(process.cpu)])}>{process.cpu.toFixed(1)}%</td>
                  <td className={cx(CELL, 'text-right')}>{bytes(process.memory)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="mt-1.5 text-2xs text-muted">
          Busiest first. CPU is a share of the whole machine. A large tree is read in turns, so a row can be a few seconds old.
        </p>
      </Section>
    </div>
  );
}
