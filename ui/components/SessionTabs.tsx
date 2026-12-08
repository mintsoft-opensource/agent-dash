'use client';

import type { ReactNode } from 'react';
import { cacheHitRatio, countNames, cumulative, modeLabel, percentOf, recap, shareOfToday, subagentName, subagentTotals, tokenKinds, tokenRows, turnView } from '@/lib/detail';
import { agentLabel } from '@/lib/agents';
import { NO_CACHE_WRITE, NO_COST, clockTime, duration, priceCell, priceModel, shortModel, shortPath, since, tokens, totalTokens, usd } from '@/lib/format';
import { contextGauge, statusLabel, statusTone } from '@/lib/sessions';
import { LOAD_TEXT, bytes, loadLevel, peak, sessionSeries, shareOfLoad, type SystemSample } from '@/lib/system';
import type { Span } from '@/lib/tape';
import type { ActivityBucket, Session, SessionDetailData, SessionStats, SubagentState } from '@/lib/types';
import { BarChart, LineChart, Spark } from './charts';
import { MiddleEllipsis } from './MiddleEllipsis';
import { STATUS_TEXT } from './status';
import { Timeline } from './Timeline';
import { TurnTape } from './TurnTape';
import { Meter, Pill, Section, button, caption, cx } from './ui';

export const ESTIMATE = 'Estimate at API list prices; subscription plans are billed differently';

const STATE_TEXT: Record<SubagentState, string> = { running: 'text-work', finished: 'text-muted', unknown: 'text-muted' };
const STATE_LABEL: Record<SubagentState, string> = { running: 'running', finished: 'finished', unknown: '—' };
const GRID = 'grid shrink-0 content-start gap-2.5';
const TILE = 'min-w-0 rounded-md border border-line bg-field/60 px-3 pt-2 pb-2.5';
const TILE_VALUE = 'truncate font-display text-[20px] leading-[1.2] font-semibold tracking-[0.04em] tabular-nums';
const TILE_NOTE = 'truncate text-[10.5px] text-muted tabular-nums';
const TABLE = 'w-full table-fixed border-collapse text-[11px] tabular-nums';
const CELL = 'truncate px-1.5 leading-[24px]';
const HEAD = 'border-b border-line-strong text-left font-display text-[9.5px] font-semibold tracking-[0.2em] text-muted';
const ROW = 'py-[3px]';
const GLOW = '[&_polyline]:drop-shadow-[0_0_3px_currentColor]';
const hhmm = (at: number) => new Date(at).toTimeString().slice(0, 5);
const clock = (at: number | null) => (at ? new Date(at).toTimeString().slice(0, 8) : '—');
const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? '' : 's'}`;

/** What a tab says while it has nothing to draw: loading, empty, or switched off. */
function Note({ children }: { children: ReactNode }) {
  return <p className="shrink-0 text-[11px] text-muted" role="status">{children}</p>;
}

function Tile({ label, value, note, tone, title, children }: { label: string; value: ReactNode; note: ReactNode; tone?: string; title?: string; children?: ReactNode }) {
  return (
    <div className={TILE} title={title}>
      <p className={caption}>{label}</p>
      <p className={cx(TILE_VALUE, tone ?? 'text-fg')}>{value}</p>
      {children}
      <p className={TILE_NOTE}>{note}</p>
    </div>
  );
}

/** First, middle and last time of the charted buckets. */
function chartAxis(activity: ActivityBucket[]): ReactNode[] | undefined {
  return activity.length > 1 ? [hhmm(activity[0].at), hhmm(activity[Math.floor(activity.length / 2)].at), 'now'] : undefined;
}

interface TabProps {
  data: SessionDetailData | null;
  /** Shown instead of the numbers until the session has been read. */
  pending: string;
}

function TurnCard({ session, stats, now }: { session: Session; stats: SessionStats; now: number }) {
  const turn = stats.turn;
  const view = turnView(session.status, turn, now);
  if (view.state === 'none') return <Note>No prompt yet.</Note>;
  const last = turn.lastTool;
  const times = stats.turns;
  return (
    <>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] items-baseline gap-x-3 gap-y-[5px] text-[11px] tabular-nums">
        <dt className={caption}>STATE</dt>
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
            <span title="The session went idle without a recorded turn duration: it was interrupted, or the record is not written yet">
              stopped <span className="text-muted">· started {clock(turn.startedAt)}</span>
            </span>
          )}
        </dd>
        <dt className={caption}>RUNNING</dt>
        <dd className={cx('min-w-0 truncate', view.running.length ? 'text-work' : 'text-muted')} title="Tool calls of this turn that have no result yet">
          {view.running.length ? countNames(view.running) : view.state === 'running' ? 'no tool right now' : '—'}
        </dd>
        <dt className={caption}>LAST TOOL</dt>
        <dd className="flex min-w-0 items-baseline gap-2">
          {last ? (
            <>
              <span className={cx('shrink-0', last.failed ? 'text-red' : 'text-fg')}>{last.name}</span>
              {last.target ? <MiddleEllipsis text={last.target} className="min-w-0 flex-1 text-muted" /> : <span className="flex-1" />}
              <span className={cx('shrink-0', last.failed ? 'text-red' : 'text-muted')}>{last.failed ? 'failed · ' : ''}{clock(last.at)}</span>
            </>
          ) : (
            <span className="text-muted">no tool call in this turn</span>
          )}
        </dd>
        <dt className={caption}>CALLS</dt>
        <dd className="min-w-0 truncate">
          {turn.toolCalls} in this turn <span className="text-muted">· {stats.toolCalls} in the session</span>
        </dd>
      </dl>
      <p className="mt-1.5 truncate text-[10.5px] text-muted tabular-nums">
        {times.timed > 0
          ? `average turn ${duration((times.averageMs ?? 0) / 1000)} · longest ${duration((times.longestMs ?? 0) / 1000)} · ${plural(times.timed, 'timed turn')}`
          : 'no turn has a recorded duration yet'}
      </p>
    </>
  );
}

export function ActivityTab({ session, now, spans, data, pending }: TabProps & { session: Session; now: number; spans: Span[] }) {
  const tone = statusTone(session.status);
  const summary = recap(session);
  const mode = modeLabel(session.permissionMode);
  const stats = data?.stats ?? null;
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5">
      <div className="grid shrink-0 grid-cols-2 gap-2.5 @max-[640px]:grid-cols-1">
        <Section title="NOW" meta={`since ${clockTime(session.statusSince)}`}>
          <p className="flex min-w-0 items-baseline gap-2">
            <b className={cx(TILE_VALUE, 'uppercase', STATUS_TEXT[tone])}>{statusLabel(session.status)}</b>
            <span className="shrink-0 text-[11px] text-muted tabular-nums">for {since(session.statusSince, now)}</span>
          </p>
          <TurnTape spans={spans} now={now} height={5} className="mt-1.5" />
          <p className="mt-0.5 flex justify-between text-[9px] text-muted" aria-hidden><span>60 min ago</span><span>now</span></p>
          <div className="mt-1.5 flex min-w-0 flex-wrap gap-1.5">
            <Pill label="MODEL">{shortModel(session.model)}</Pill>
            {mode && <Pill label="MODE" title={`Permission mode: ${session.permissionMode}`}>{mode}</Pill>}
            {session.effort && <Pill label="EFFORT" title="Reasoning effort of the latest reply">{session.effort}</Pill>}
            {session.branch && <Pill label="BRANCH">{session.branch}</Pill>}
          </div>
        </Section>
        <Section title={stats && stats.turn.number > 0 ? `TURN ${stats.turn.number}` : 'TURN'} meta={stats ? `${plural(stats.turns.turns, 'turn')} so far` : undefined}>
          {stats ? <TurnCard session={session} stats={stats} now={now} /> : <Note>{pending}</Note>}
        </Section>
      </div>

      {summary && (
        <p className="line-clamp-2 shrink-0 text-[11.5px] leading-snug text-fg/85 select-text" title={summary.text}>
          <span className={cx(caption, 'mr-2')}>{summary.label}</span>
          {summary.text}
        </p>
      )}
      <MiddleEllipsis
        text={`${shortPath(session.cwd)} · pid ${session.pid ?? '—'} · v${session.version ?? '?'} · started ${clockTime(session.startedAt)}`}
        className="shrink-0 text-[10.5px] text-muted select-text"
      />

      <Section title="TIMELINE" meta={data ? `latest ${plural(data.timeline.length, 'event')}` : undefined} className="flex min-h-[280px] flex-1 flex-col">
        {data ? <Timeline sessionKey={session.key} events={data.timeline} /> : <Note>{pending}</Note>}
      </Section>
    </div>
  );
}

export function TokensTab({ session, data, pending }: TabProps & { session: Session }) {
  const stats = data?.stats ?? null;
  if (!stats) return <Note>{pending}</Note>;
  const kinds = tokenKinds(stats.usage);
  const all = totalTokens(stats.usage);
  const hit = cacheHitRatio(stats.usage);
  const activity = stats.activity;
  const context = stats.context;
  const axis = chartAxis(activity);
  const minutes = Math.round(stats.bucketMs / 60_000);
  const gauge = contextGauge(session);
  const marks = context.flatMap((bucket, index) => (bucket.compactions > 0 ? [index] : []));
  return (
    <div className={cx(GRID, '@min-[760px]:grid-cols-2')}>
      <Section title="TOKEN BREAKDOWN" meta={`${tokens(all)} tokens`}>
        <table className={TABLE}>
          <tbody>
            {kinds.map((kind) => (
              <tr key={kind.key} title={`${kind.label}: ${kind.tokens.toLocaleString('en-US')} tokens, ${kind.share.toFixed(1)}% of all`}>
                <td className={cx(ROW, 'w-[15ch] truncate pr-2 text-muted')}>{kind.label}</td>
                <td className={ROW}><Meter value={kind.share} /></td>
                <td className={cx(ROW, 'w-[8ch] text-right')}>{tokens(kind.tokens)}</td>
                <td className={cx(ROW, 'w-[6ch] text-right text-muted')}>{Math.round(kind.share)}%</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="mt-1 truncate text-[10.5px] text-muted" title="Cache reads divided by all prompt tokens (input, cache reads and cache writes)">
          cache hit ratio <span className="text-fg tabular-nums">{hit === null ? '—' : `${(hit * 100).toFixed(1)}%`}</span> of the prompt tokens
        </p>
      </Section>

      <Section title="BY MODEL" meta={`${stats.models.length} used`}>
        {stats.models.length === 0 ? (
          <Note>No reply read yet.</Note>
        ) : (
          <table className={TABLE}>
            <tbody>
              {stats.models.map((model) => {
                const share = percentOf(totalTokens(model.usage), all);
                return (
                  <tr key={model.model} title={`${model.model}: ${totalTokens(model.usage).toLocaleString('en-US')} tokens`}>
                    <td className={cx(ROW, 'w-[15ch] truncate pr-2')}>{shortModel(model.model)}</td>
                    <td className={ROW}><Meter value={share} /></td>
                    <td className={cx(ROW, 'w-[8ch] text-right')}>{tokens(totalTokens(model.usage))}</td>
                    <td className={cx(ROW, 'w-[6ch] text-right text-muted')}>{Math.round(share)}%</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
        <p className="mt-1 truncate text-[10.5px] text-muted">main session and subagents together</p>
      </Section>

      <Section title="TOKENS OVER TIME" meta={activity.length ? `per ${minutes} min` : undefined} className="@min-[760px]:col-span-2">
        {activity.length === 0 ? (
          <Note>No timed replies yet.</Note>
        ) : (
          <BarChart
            stacks={[{ values: activity.map((bucket) => bucket.tokens), className: 'fill-work/80' }]}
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
        title="CONTEXT"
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
          <p className="mt-1.5 text-[10.5px] text-muted">No compaction so far. Sizes are estimates from the usage each reply reports.</p>
        ) : (
          <ul className="mt-1.5 grid gap-[2px] text-[11px] tabular-nums">
            {[...stats.compactions].reverse().map((item, index) => (
              <li key={index} className="grid grid-cols-[8ch_minmax(0,1fr)] gap-2">
                <span className="text-muted">{clock(item.at)}</span>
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

export function CostTab({ data, pending, todayCost, onShowPrices }: TabProps & { todayCost: number | null; onShowPrices: () => void }) {
  const stats = data?.stats ?? null;
  if (!stats) return <Note>{pending}</Note>;
  const rows = tokenRows(stats);
  const total = stats.cost.input + stats.cost.output + stats.cost.cacheRead + stats.cost.cacheWrite;
  const activity = stats.activity;
  const spent = cumulative(activity.map((bucket) => bucket.cost));
  const axis = chartAxis(activity);
  const pace = stats.pace;
  const share = shareOfToday(pace.today, todayCost);
  const priced = stats.models.filter((model) => model.price !== null);
  const unpriced = stats.models.filter((model) => model.price === null);
  return (
    <div className={GRID}>
      <div className="grid grid-cols-4 gap-2.5 @max-[760px]:grid-cols-2 @max-[360px]:grid-cols-1" title={ESTIMATE}>
        <Tile label="EST. COST" value={usd(total, stats.costPartial)} note="whole session, API list prices" />
        <Tile label="LAST HOUR" value={`${usd(pace.lastHour)}/h`} note="est., the latest 60 minutes" />
        <Tile label="WHILE ACTIVE" value={pace.perActiveHour === null ? '—' : `${usd(pace.perActiveHour)}/h`} note="est., per hour of activity" />
        <Tile
          label="TODAY"
          value={usd(pace.today)}
          note={share === null ? "est.; today's total is not read yet" : `est., ${share > 0 && share < 1 ? '<1' : Math.round(share)}% of today's ${usd(todayCost)}`}
        />
      </div>

      <div className="grid gap-2.5 @min-[760px]:grid-cols-2">
        <Section title="EST. COST BY CATEGORY" meta={`est. ${usd(total, stats.costPartial)}`}>
          <table className={TABLE}>
            <tbody>
              {rows.map((row) => (
                <tr key={row.key} title={`${row.label}: ${Math.round(row.costShare)}% of the estimated cost, ${Math.round(row.share)}% of the tokens`}>
                  <td className={cx(ROW, 'w-[13ch] truncate pr-2 text-muted')}>{row.label}</td>
                  <td className={ROW}><Meter value={row.costShare} /></td>
                  <td className={cx(ROW, 'w-[9ch] text-right')}>{usd(row.cost)}</td>
                  <td className={cx(ROW, 'w-[8ch] text-right text-muted')}>{tokens(row.tokens)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="mt-1 truncate text-[10.5px] text-muted">cache writes of both lifetimes are one category</p>
        </Section>

        <Section title="EST. COST BY MODEL" meta={`${stats.models.length} used`}>
          {stats.models.length === 0 ? (
            <Note>No reply read yet.</Note>
          ) : (
            <table className={TABLE}>
              <tbody>
                {stats.models.map((model) => (
                  <tr key={model.model} title={model.cost === null ? `${model.model}: ${NO_COST}` : `${model.model}: ${ESTIMATE}`}>
                    <td className={cx(ROW, 'w-[13ch] truncate pr-2')}>{shortModel(model.model)}</td>
                    <td className={ROW}><Meter value={percentOf(model.cost ?? 0, total)} /></td>
                    <td className={cx(ROW, 'w-[9ch] text-right', model.cost === null && 'text-muted')}>{usd(model.cost)}</td>
                    <td className={cx(ROW, 'w-[8ch] text-right text-muted')}>{tokens(totalTokens(model.usage))}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <p className="mt-1 truncate text-[10.5px] text-muted">main session and subagents together</p>
        </Section>
      </div>

      <Section title="EST. COST OVER TIME" meta={activity.length ? `est. ${usd(spent[spent.length - 1] ?? 0)} in view` : undefined}>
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

      <Section title="PRICES USED" meta="US dollars per million tokens">
        {priced.length === 0 ? (
          <Note>No model with a known list price yet.</Note>
        ) : (
          <table className={TABLE}>
            <thead>
              <tr>
                <th className={cx(CELL, HEAD)}>MODEL</th>
                <th className={cx(CELL, HEAD, 'w-[8ch] text-right')}>IN</th>
                <th className={cx(CELL, HEAD, 'w-[8ch] text-right')}>OUT</th>
                <th className={cx(CELL, HEAD, 'w-[13ch] text-right')} title="Cache read">CACHE RD</th>
                <th className={cx(CELL, HEAD, 'w-[10ch] text-right @max-[460px]:hidden')} title="Cache write, 5 minutes">WR 5M</th>
                <th className={cx(CELL, HEAD, 'w-[10ch] text-right @max-[460px]:hidden')} title="Cache write, 1 hour">WR 1H</th>
              </tr>
            </thead>
            <tbody>
              {priced.map(({ model, price }) =>
                price ? (
                  <tr key={model} className="border-b border-line/40" title={model}>
                    <td className={cx(CELL, 'truncate')}>{priceModel(price)}</td>
                    <td className={cx(CELL, 'text-right')}>{price.input.toFixed(2)}</td>
                    <td className={cx(CELL, 'text-right')}>{price.output.toFixed(2)}</td>
                    <td className={cx(CELL, 'text-right')}>{price.cacheRead.toFixed(2)}</td>
                    <td className={cx(CELL, 'text-right @max-[460px]:hidden')} title={price.cacheWrite5m === null ? NO_CACHE_WRITE : undefined}>{priceCell(price.cacheWrite5m)}</td>
                    <td className={cx(CELL, 'text-right @max-[460px]:hidden')} title={price.cacheWrite1h === null ? NO_CACHE_WRITE : undefined}>{priceCell(price.cacheWrite1h)}</td>
                  </tr>
                ) : null,
              )}
            </tbody>
          </table>
        )}
        {unpriced.length > 0 && (
          <p className="mt-1.5 text-[10.5px] text-muted">
            No list price known for {unpriced.map((model) => shortModel(model.model)).join(', ')}: those tokens are not in the estimate.
          </p>
        )}
        <div className="mt-2 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1.5">
          <button className={button('quiet')} onClick={onShowPrices} title="Opens Settings at the price list every estimate uses">FULL PRICE TABLE</button>
          <span className="min-w-0 text-[10.5px] text-muted">Every amount here is an estimate at API list prices; subscription plans are billed differently.</span>
        </div>
      </Section>
    </div>
  );
}

export function AgentsTab({ session, data, pending }: TabProps & { session: Session }) {
  if (session.subagents === 0) return <Note>This session has not started a subagent.</Note>;
  if (!data) return <Note>{pending}</Note>;
  const subagents = data.subagents;
  if (subagents.length === 0) return <Note>Reading the subagent transcripts…</Note>;
  const totals = subagentTotals(subagents);
  const wide = '@max-[620px]:hidden';
  const wider = '@max-[460px]:hidden';
  return (
    <div className={GRID}>
      <Section title={`SUBAGENTS ${session.subagents}`} meta={`${tokens(totalTokens(session.subagentUsage))} · est. ${usd(session.subagentCost, session.subagentCostPartial)}`}>
        <table className={TABLE}>
          <thead>
            <tr>
              <th className={cx(CELL, HEAD, 'w-[26%] @max-[460px]:w-auto')}>TYPE</th>
              <th className={cx(CELL, HEAD, wider)}>DESCRIPTION</th>
              <th className={cx(CELL, HEAD, 'w-[13ch]', wide)}>MODEL</th>
              <th className={cx(CELL, HEAD, 'w-[10ch] text-right')}>TOKENS</th>
              <th className={cx(CELL, HEAD, 'w-[12ch] text-right')} title={ESTIMATE}>EST. COST</th>
              <th className={cx(CELL, HEAD, 'w-[11ch]')}>STATE</th>
            </tr>
          </thead>
          <tbody>
            {subagents.map((subagent) => (
              <tr key={subagent.id} className="border-b border-line/40">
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
              <td className={cx(CELL, caption, 'border-t border-line-strong')}>TOTAL · {subagents.length}</td>
              <td className={cx(CELL, caption, 'border-t border-line-strong', wider)}>{totals.running ? `${totals.running} RUNNING` : ''}</td>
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

export function ToolsTab({ data, pending }: TabProps) {
  const stats = data?.stats ?? null;
  if (!stats) return <Note>{pending}</Note>;
  const busiest = Math.max(1, ...stats.tools.map((tool) => tool.calls));
  return (
    <div className={cx(GRID, '@min-[760px]:grid-cols-2')}>
      <Section title="TOOLS" meta={`${plural(stats.tools.length, 'kind')} · ${plural(stats.toolCalls, 'call')} · ${stats.toolErrors} failed`}>
        {stats.tools.length === 0 ? (
          <Note>No tool call yet.</Note>
        ) : (
          <table className={TABLE}>
            <tbody>
              {stats.tools.map((tool) => (
                <tr key={tool.name} title={`${tool.name}: ${plural(tool.calls, 'call')}, ${tool.errors} failed`}>
                  <td className={cx(ROW, 'w-[40%] truncate pr-2')}>{tool.name}</td>
                  <td className={ROW}><Meter value={percentOf(tool.calls, busiest)} /></td>
                  <td className={cx(ROW, 'w-[6ch] text-right')}>{tool.calls}</td>
                  <td className={cx(ROW, 'w-[8ch] text-right', tool.errors > 0 ? 'text-red' : 'text-muted')}>{tool.errors > 0 ? `${tool.errors} err` : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>

      <Section title="FILES TOUCHED" meta={stats.filesTotal ? `${plural(stats.filesTotal, 'file')} · ${plural(stats.edits, 'edit')}` : undefined}>
        {stats.files.length === 0 ? (
          <Note>No Edit or Write call yet.</Note>
        ) : (
          <ul className="text-[11px]">
            {stats.files.map((file) => (
              <li key={file.path} className="flex min-w-0 items-baseline gap-2 py-[3px]">
                <MiddleEllipsis text={file.path} className="min-w-0 flex-1" />
                <span className="shrink-0 text-muted tabular-nums">{file.edits}×</span>
              </li>
            ))}
            {stats.filesTotal > stats.files.length && <li className="py-[3px] text-muted">and {stats.filesTotal - stats.files.length} more</li>}
          </ul>
        )}
      </Section>

      <Section title="FAILED CALLS" meta={`${stats.toolErrors} in all`} className="@min-[760px]:col-span-2">
        {stats.failures.length === 0 ? (
          <Note>{stats.toolErrors === 0 ? 'No tool call has failed.' : 'The failed calls are older than what is kept.'}</Note>
        ) : (
          <ul className="text-[11px] tabular-nums">
            {stats.failures.map((failure, index) => (
              <li key={index} className="grid grid-cols-[8ch_7ch_minmax(0,1fr)] items-baseline gap-2 py-[3px]">
                <span className="text-muted">{clock(failure.at)}</span>
                <span className="truncate text-muted">turn {failure.turn}</span>
                <MiddleEllipsis text={failure.text} className="text-red" />
              </li>
            ))}
          </ul>
        )}
        {stats.failures.length > 0 && stats.toolErrors > stats.failures.length && (
          <p className="mt-1 text-[10.5px] text-muted">Newest first: the latest {stats.failures.length} of {stats.toolErrors}.</p>
        )}
      </Section>
    </div>
  );
}

export function SystemTab({ session, system }: { session: Session; system: SystemSample[] | null }) {
  if (system === null) return <Note>System sampling is off. Turn it on in Settings, under GENERAL, to see this session&apos;s processes.</Note>;
  if (session.pid === null) return <Note>{agentLabel(session.agent)} runs this session without a process the app can see, so there is nothing to sample.</Note>;
  const series = sessionSeries(system, session.key);
  const latest = series.latest;
  const last = system[system.length - 1];
  if (!latest || !last) return <Note>{system.length < 2 ? 'Collecting the first samples…' : 'No process sample for this session yet.'}</Note>;
  const capacity = Math.max(2, series.cpu.length);
  const ofLoad = shareOfLoad(latest.cpu, last.cpu);
  return (
    <div className={GRID}>
      <div className="grid grid-cols-3 gap-2.5 @max-[640px]:grid-cols-1">
        <Tile
          label="CPU"
          value={`${latest.cpu.toFixed(1)}%`}
          tone={LOAD_TEXT[loadLevel(latest.cpu)]}
          note={`of the whole machine${ofLoad === null ? '' : ` · ${Math.round(ofLoad)}% of the CPU in use`}`}
          title="Summed over the session's process and its children"
        >
          <span className={cx('my-1 block', GLOW)}>
            <Spark values={series.cpu} capacity={capacity} max={Math.max(5, peak(series.cpu))} height={22} className="text-phosphor" ariaLabel={`Session CPU over the last minutes, now ${latest.cpu.toFixed(1)}%`} />
          </span>
        </Tile>
        <Tile label="MEMORY" value={bytes(latest.memory)} note={`${latest.memoryShare.toFixed(1)}% of ${bytes(last.memoryTotal)}`} title="Resident memory, summed over the session's process and its children">
          <span className={cx('my-1 block', GLOW)}>
            <Spark values={series.memory} capacity={capacity} max={Math.max(1, peak(series.memory))} height={22} className="text-ice" ariaLabel={`Session memory over the last minutes, now ${bytes(latest.memory)}`} />
          </span>
        </Tile>
        <Tile label="PROCESSES" value={latest.children + 1} note={`pid ${latest.pid} and ${latest.children} child process${latest.children === 1 ? '' : 'es'}`}>
          <p className={cx(TILE_NOTE, 'my-1')}>sampled {clock(last.at)} · every refresh</p>
        </Tile>
      </div>

      <Section title="PROCESS TREE" meta={`${latest.processes.length} of ${latest.children + 1} listed`}>
        {latest.processes.length === 0 ? (
          <Note>No process reading yet.</Note>
        ) : (
          <table className={TABLE}>
            <thead>
              <tr>
                <th className={cx(CELL, HEAD)}>NAME</th>
                <th className={cx(CELL, HEAD, 'w-[9ch] text-right')}>PID</th>
                <th className={cx(CELL, HEAD, 'w-[8ch] text-right')}>CPU</th>
                <th className={cx(CELL, HEAD, 'w-[10ch] text-right')}>MEMORY</th>
              </tr>
            </thead>
            <tbody>
              {latest.processes.map((process) => (
                <tr key={process.pid} className="border-b border-line/40">
                  <td className={CELL} title={process.name}>
                    {process.name || '—'}
                    {process.pid === latest.pid && <span className="ml-2 text-[9.5px] tracking-[0.15em] text-muted">SESSION</span>}
                  </td>
                  <td className={cx(CELL, 'text-right text-muted')}>{process.pid}</td>
                  <td className={cx(CELL, 'text-right', LOAD_TEXT[loadLevel(process.cpu)])}>{process.cpu.toFixed(1)}%</td>
                  <td className={cx(CELL, 'text-right')}>{bytes(process.memory)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="mt-1.5 text-[10.5px] text-muted">
          Busiest first. CPU is a share of the whole machine. A large tree is read in turns, so a row can be a few seconds old.
        </p>
      </Section>
    </div>
  );
}
