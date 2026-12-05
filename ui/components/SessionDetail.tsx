'use client';

import { useEffect, useRef, useState } from 'react';
import { modeLabel, recap, subagentName, subagentTotals } from '@/lib/detail';
import { clockTime, shortModel, shortPath, since, tokens, totalTokens, usd } from '@/lib/format';
import type { AgentLink } from '@/lib/link';
import { contextGauge, contextTitle, statusLabel, statusTone, type Level } from '@/lib/sessions';
import type { OpenTarget, Session, Subagent, SubagentState, TimelineEvent, TimelineKind } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { STATUS_TEXT } from './status';
import { Panel, Pill, button, caption, cx } from './ui';

const KIND_LABEL: Record<TimelineKind, string> = { prompt: 'YOU', reply: 'AI', tool: 'TOOL', compact: 'SYS' };
const KIND_TEXT: Record<TimelineKind, string> = { prompt: 'text-ice', reply: 'text-fg', tool: 'text-phosphor-dim', compact: 'text-amber' };
const LEVEL_TEXT: Record<Level, string> = { ok: 'text-fg', warn: 'text-amber', crit: 'text-red' };
const STATE_TEXT: Record<SubagentState, string> = { running: 'text-work', finished: 'text-muted', unknown: 'text-muted' };
const STATE_LABEL: Record<SubagentState, string> = { running: 'running', finished: 'finished', unknown: '—' };
const HERO = 'min-w-0 rounded-md border border-line bg-field/60 px-3 pt-2 pb-2.5';
const HERO_VALUE = 'truncate font-display text-[22px] leading-[1.15] font-semibold tracking-[0.04em] tabular-nums';
const SUB_CELL = 'truncate px-1.5 leading-[24px]';

type View = 'timeline' | 'subagents';

interface Props {
  link: AgentLink;
  session: Session;
  now: number;
  intervalMs: number;
  onCopyResume: () => void;
  onOpen: (target: OpenTarget) => void;
  onClose: () => void;
}

export function SessionDetail({ link, session, now, intervalMs, onCopyResume, onOpen, onClose }: Props) {
  const [events, setEvents] = useState<TimelineEvent[]>([]);
  const [subagents, setSubagents] = useState<Subagent[]>([]);
  const [view, setView] = useState<View>('timeline');
  const [error, setError] = useState<string | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const stick = useRef(true);
  const id = session.sessionId;

  useEffect(() => {
    stick.current = true;
    setEvents([]);
    setSubagents([]);
    setView('timeline');
  }, [id]);

  useEffect(() => {
    let alive = true;
    const load = () =>
      (view === 'timeline' ? link.timeline(id).then((next) => alive && setEvents(next)) : link.subagents(id).then((next) => alive && setSubagents(next))).then(
        () => alive && setError(null),
        (reason) => alive && setError(String(reason)),
      );
    void load();
    const timer = setInterval(load, Math.max(1000, intervalMs));
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link, id, view, intervalMs]);

  useEffect(() => {
    const node = list.current;
    if (node && stick.current) node.scrollTop = node.scrollHeight;
  }, [events, view]);

  const tone = statusTone(session.status);
  const usage = session.usage;
  const gauge = contextGauge(session);
  const summary = recap(session);
  const mode = modeLabel(session.permissionMode);
  const totals = subagentTotals(subagents);

  return (
    <Panel
      title={<span className="truncate" title={session.title ?? session.name}>{session.title ?? session.name}</span>}
      meta={
        <span className="flex items-center gap-3">
          <span className="truncate">{session.name}</span>
          <button className="cursor-pointer text-muted hover:text-phosphor" onClick={onClose} title="Close (esc)" aria-label="Close">✕</button>
        </span>
      }
      className="flex min-h-0 flex-col"
    >
      {summary && (
        <p className="mb-2.5 line-clamp-2 text-[11.5px] leading-snug text-fg/85 select-text" title={summary.text}>
          <span className={cx(caption, 'mr-2')}>{summary.label}</span>
          {summary.text}
        </p>
      )}

      <div className="grid grid-cols-3 gap-2">
        <div className={HERO}>
          <p className={caption}>STATUS</p>
          <p className={cx(HERO_VALUE, 'uppercase', STATUS_TEXT[tone])}>{statusLabel(session.status)}</p>
          <p className="truncate text-[11px] text-muted tabular-nums">for {since(session.statusSince, now)}</p>
        </div>
        <div className={HERO} title={gauge ? contextTitle(gauge) : 'Context window estimate: no reply read yet'}>
          <p className={caption}>CONTEXT</p>
          <p className={cx(HERO_VALUE, gauge ? LEVEL_TEXT[gauge.level] : 'text-muted')}>{gauge ? `${Math.round(gauge.percent)}%` : '—'}</p>
          {gauge ? (
            <p className="flex items-center gap-2 text-[11px] text-muted tabular-nums">
              <ContextGauge session={session} bare className="min-w-[36px] flex-1" />
              <span className="shrink-0">{tokens(gauge.tokens)} / {tokens(gauge.window)} est.</span>
            </p>
          ) : (
            <p className="text-[11px] text-muted">no reply read yet</p>
          )}
        </div>
        <div className={HERO} title="Estimate at Anthropic API list prices; subscription plans are billed differently">
          <p className={caption}>EST. COST</p>
          <p className={cx(HERO_VALUE, 'text-fg')}>{usd(session.cost, session.costPartial)}</p>
          <p className="truncate text-[11px] text-muted tabular-nums">{tokens(totalTokens(usage))} tokens</p>
        </div>
      </div>

      <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
        <Pill label="MODEL">{shortModel(session.model)}</Pill>
        {mode && <Pill label="MODE" title={`Permission mode: ${session.permissionMode}`}>{mode}</Pill>}
        {session.effort && <Pill label="EFFORT" title="Reasoning effort of the latest reply">{session.effort}</Pill>}
        {session.branch && <Pill label="BRANCH">{session.branch}</Pill>}
      </div>

      <dl className="mt-2.5 flex flex-wrap gap-x-5 gap-y-1 text-[11.5px] tabular-nums">
        {[
          ['IN · OUT', `${tokens(usage.input)} · ${tokens(usage.output)}`],
          ['CACHE R · W', `${tokens(usage.cacheRead)} · ${tokens(usage.cacheWrite5m + usage.cacheWrite1h)}`],
          ['PROMPTS · TOOLS', `${session.prompts} · ${session.tools}`],
        ].map(([label, value]) => (
          <div key={label} className="flex items-baseline gap-2">
            <dt className={caption}>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>

      <p className="mt-1.5 truncate text-[10.5px] text-muted select-text" title={`${session.cwd}\npid ${session.pid} · Claude Code ${session.version ?? '?'} · started ${clockTime(session.startedAt)}`}>
        {shortPath(session.cwd)} · pid {session.pid} · v{session.version ?? '?'} · started {clockTime(session.startedAt)}
      </p>

      <div className="mt-2.5 flex flex-wrap gap-1.5">
        <button className={button('on')} onClick={onCopyResume} title="Copy `claude --resume <id>` (c)">COPY RESUME</button>
        <button className={button()} onClick={() => onOpen('terminal')} title="Open a terminal in this folder (t)">TERMINAL</button>
        <button className={button()} onClick={() => onOpen('folder')} title="Show this folder (o)">FOLDER</button>
      </div>

      <div className="mt-3 flex items-center gap-1.5 border-b border-line pb-1.5" role="tablist">
        <button role="tab" aria-selected={view === 'timeline'} className={button(view === 'timeline' ? 'on' : 'quiet')} onClick={() => setView('timeline')}>TIMELINE</button>
        <button role="tab" aria-selected={view === 'subagents'} className={button(view === 'subagents' ? 'on' : 'quiet')} onClick={() => setView('subagents')}>
          SUBAGENTS {session.subagents}
        </button>
        {session.subagents > 0 && (
          <span className="ml-auto truncate text-[10.5px] text-muted tabular-nums" title="Part of this session's tokens and estimated cost that its subagents used">
            subagents {tokens(totalTokens(session.subagentUsage))} · est. {usd(session.subagentCost, session.subagentCostPartial)}
          </span>
        )}
      </div>
      {error && <p className="mt-1 text-red">{error}</p>}

      {view === 'timeline' && (
        <>
          {!session.transcript && <p className="mt-2 text-muted">Waiting for this session&apos;s transcript…</p>}
          <ol
            ref={list}
            className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin] select-text"
            onScroll={(event) => {
              const node = event.currentTarget;
              stick.current = node.scrollHeight - node.scrollTop - node.clientHeight < 24;
            }}
          >
            {events.map((event, index) => (
              <li key={index} className="grid grid-cols-[8ch_4.5ch_minmax(0,1fr)] gap-2 border-b border-line/40 py-1 text-[11px] leading-snug">
                <span className="text-muted tabular-nums">{event.at ? new Date(event.at).toTimeString().slice(0, 8) : ''}</span>
                <span className={cx('font-display text-[9.5px] tracking-[0.15em]', KIND_TEXT[event.kind])}>{KIND_LABEL[event.kind]}</span>
                <span className={cx('break-words', KIND_TEXT[event.kind])}>{event.text}</span>
              </li>
            ))}
          </ol>
        </>
      )}

      {view === 'subagents' && (
        <div className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]">
          {session.subagents === 0 ? (
            <p className="mt-2 text-muted">This session has not started a subagent.</p>
          ) : (
            <table className="w-full table-fixed border-collapse text-[11px] tabular-nums">
              <thead className="sticky top-0 z-1 bg-surface text-left font-display text-[9.5px] tracking-[0.2em] text-muted">
                <tr>
                  <th className={cx(SUB_CELL, 'w-[26%] border-b border-line-strong font-semibold')}>TYPE</th>
                  <th className={cx(SUB_CELL, 'border-b border-line-strong font-semibold')}>DESCRIPTION</th>
                  <th className={cx(SUB_CELL, 'w-[12ch] border-b border-line-strong font-semibold')}>MODEL</th>
                  <th className={cx(SUB_CELL, 'w-[10ch] border-b border-line-strong text-right font-semibold')}>TOKENS</th>
                  <th className={cx(SUB_CELL, 'w-[13ch] border-b border-line-strong text-right font-semibold')} title="Estimate at API list prices">EST. COST</th>
                  <th className={cx(SUB_CELL, 'w-[11ch] border-b border-line-strong font-semibold')}>STATE</th>
                </tr>
              </thead>
              <tbody>
                {subagents.map((subagent) => (
                  <tr key={subagent.id} className="border-b border-line/40">
                    <td className={cx(SUB_CELL, !subagent.agentType && 'text-muted')} title={subagent.agentType ? `${subagent.agentType}\n${subagent.id}` : `${subagent.id} (no meta.json)`}>
                      {subagentName(subagent)}
                    </td>
                    <td className={cx(SUB_CELL, 'text-muted')} title={subagent.description ?? undefined}>{subagent.description ?? '—'}</td>
                    <td className={cx(SUB_CELL, 'text-muted')} title={subagent.model ?? undefined}>{shortModel(subagent.model)}</td>
                    <td className={cx(SUB_CELL, 'text-right')}>{tokens(totalTokens(subagent.usage))}</td>
                    <td className={cx(SUB_CELL, 'text-right')}>{usd(subagent.cost, subagent.costPartial)}</td>
                    <td className={cx(SUB_CELL, STATE_TEXT[subagent.state])} title={subagent.state === 'unknown' ? 'No finished flag and no activity for 10 minutes' : `last activity ${clockTime(subagent.lastActivity)}`}>
                      {STATE_LABEL[subagent.state]}
                    </td>
                  </tr>
                ))}
              </tbody>
              {subagents.length > 0 && (
                <tfoot className="sticky bottom-0 bg-surface">
                  <tr>
                    <td className={cx(SUB_CELL, caption, 'border-t border-line-strong')} colSpan={3}>
                      TOTAL · {subagents.length} SUBAGENT{subagents.length === 1 ? '' : 'S'}{totals.running ? ` · ${totals.running} RUNNING` : ''}
                    </td>
                    <td className={cx(SUB_CELL, 'border-t border-line-strong text-right')}>{tokens(totals.tokens)}</td>
                    <td className={cx(SUB_CELL, 'border-t border-line-strong text-right')}>{usd(totals.cost, totals.costPartial)}</td>
                    <td className="border-t border-line-strong" />
                  </tr>
                </tfoot>
              )}
            </table>
          )}
        </div>
      )}
    </Panel>
  );
}
