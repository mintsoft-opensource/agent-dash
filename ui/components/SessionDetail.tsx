'use client';

import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { NO_COST, resumeTitle, since, tokens, totalTokens, usd } from '@/lib/format';
import { DETAIL_TABS, DETAIL_TAB_LABEL, stepDetailTab, type DetailTab } from '@/lib/layout';
import { agentLabel } from '@/lib/agents';
import type { AgentLink } from '@/lib/link';
import { contextGauge, contextTitle, statusLabel, statusTone, type Level } from '@/lib/sessions';
import type { SystemSample } from '@/lib/system';
import type { Span } from '@/lib/tape';
import type { OpenTarget, Session, SessionDetailData } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { AgentGlyph, Icon, type IconName } from './icons';
import { ActivityTab, AgentsTab, CostTab, ESTIMATE, SystemTab, TokensTab, ToolsTab } from './SessionTabs';
import { INFERRED_TITLE, STATUS_TEXT, lamp } from './status';
import { Panel, button, caption, cx } from './ui';

const LEVEL_TEXT: Record<Level, string> = { ok: 'text-fg', warn: 'text-amber', crit: 'text-red' };
const TAB_ICON: Record<DetailTab, IconName> = { activity: 'turn', tokens: 'token', cost: 'cost', agents: 'subagent', tools: 'tool', system: 'cpu' };
const METRIC = 'flex min-w-0 items-center gap-2';
const ACTION = 'flex items-center gap-1.5';

interface Props {
  link: AgentLink;
  session: Session;
  now: number;
  intervalMs: number;
  /** Status history of the last hour, for the turn tape. */
  spans: Span[];
  /** System samples; null when sampling is switched off. */
  system: SystemSample[] | null;
  /** The open tab. It belongs to the app, so it stays when another session is picked. */
  tab: DetailTab;
  onTab: (tab: DetailTab) => void;
  /** Everything estimated for today, from the usage index; null until it is known. */
  todayCost: number | null;
  onCopyResume: () => void;
  onOpen: (target: OpenTarget) => void;
  onShowPrices: () => void;
}

export function SessionDetail({ link, session, now, intervalMs, spans, system, tab, onTab, todayCost, onCopyResume, onOpen, onShowPrices }: Props) {
  const [data, setData] = useState<SessionDetailData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const id = session.key;

  useEffect(() => {
    setData(null);
    setError(null);
  }, [id]);

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [id, tab]);

  useEffect(() => {
    let alive = true;
    const load = () =>
      link.detail(id).then(
        (next) => {
          if (!alive) return;
          setData(next);
          setError(null);
        },
        (reason) => alive && setError(String(reason)),
      );
    void load();
    const timer = setInterval(load, Math.max(1000, intervalMs));
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link, id, intervalMs]);

  const tone = statusTone(session.status);
  const gauge = contextGauge(session);
  const pending = error ? 'The session could not be read.' : session.transcript ? 'Reading the session…' : "Waiting for this session's transcript…";
  const failed = data?.stats.toolErrors ?? 0;

  const onTabKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    const next = stepDetailTab(tab, event.key === 'ArrowRight' ? 1 : -1);
    onTab(next);
    document.getElementById(`detail-tab-${next}`)?.focus();
  };

  return (
    <Panel className="@container flex min-h-0 flex-1 flex-col">
      <header className="flex min-w-0 shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5">
        <h2 className="flex min-w-0 flex-[1_1_220px] items-center gap-2" title={`${agentLabel(session.agent)} session ${session.sessionId}`}>
          <AgentGlyph agent={session.agent} size={18} />
          <span className="shrink-0 font-display text-[10.5px] tracking-[0.12em] text-muted">{agentLabel(session.agent)}</span>
          <span className="max-w-[55%] shrink-0 truncate font-display text-[13px] font-semibold tracking-[0.12em] text-fg">{session.name}</span>
          {session.title && <span className="min-w-0 truncate text-[11.5px] text-muted" title={session.title}>{session.title}</span>}
        </h2>
        <div className="flex min-w-0 flex-wrap gap-1.5">
          <button className={cx(button('on'), ACTION)} disabled={!session.resumeCommand} onClick={onCopyResume} title={`${resumeTitle(agentLabel(session.agent), session.resumeCommand)}${session.resumeCommand ? ' (c)' : ''}`}><Icon name="copy" size={13} />COPY RESUME</button>
          <button className={cx(button(), ACTION)} onClick={() => onOpen('terminal')} title="Open a terminal in this folder (t)"><Icon name="terminal" size={13} />TERMINAL</button>
          <button className={cx(button(), ACTION)} onClick={() => onOpen('folder')} title="Show this folder (o)"><Icon name="folder" size={13} />FOLDER</button>
        </div>
      </header>

      <div className="mt-2 flex min-w-0 shrink-0 flex-wrap items-center gap-x-5 gap-y-1 text-[11px] tabular-nums">
        <span className={METRIC}>
          <i className={cx('size-[7px] shrink-0 rounded-full', lamp(tone, session.statusInferred))} title={session.statusInferred ? INFERRED_TITLE : undefined} aria-hidden={!session.statusInferred} role={session.statusInferred ? 'img' : undefined} aria-label={session.statusInferred ? INFERRED_TITLE : undefined} />
          <b className={cx('truncate font-display text-[12px] tracking-[0.14em] uppercase', STATUS_TEXT[tone])}>{statusLabel(session.status)}</b>
          <span className="shrink-0 text-muted">for {since(session.statusSince, now)}</span>
        </span>
        <span className={METRIC} title={gauge ? contextTitle(gauge) : 'Context window estimate: no reply read yet'}>
          <span className={caption}>CONTEXT</span>
          {gauge ? (
            <>
              <ContextGauge session={session} bare className="w-20 shrink-0" />
              <b className={cx('font-normal', LEVEL_TEXT[gauge.level])}>{Math.round(gauge.percent)}%</b>
              <span className="truncate text-muted @max-[560px]:hidden">{tokens(gauge.tokens)} / {tokens(gauge.window)} est.</span>
            </>
          ) : (
            <span className="text-muted">—</span>
          )}
        </span>
        <span className={METRIC} title={session.cost === null ? NO_COST : ESTIMATE}>
          <span className={caption}>EST. COST</span>
          <b className="font-normal text-fg">{usd(session.cost, session.costPartial)}</b>
          <span className="truncate text-muted @max-[560px]:hidden">{tokens(totalTokens(session.usage))} tokens</span>
        </span>
      </div>

      <div className="mt-2.5 flex min-w-0 shrink-0 border-b border-line" role="tablist" aria-label="Session detail" onKeyDown={onTabKey}>
        {DETAIL_TABS.map((item, index) => {
          const on = item === tab;
          const count = item === 'agents' ? session.subagents : item === 'tools' ? failed : 0;
          return (
            <button
              key={item}
              id={`detail-tab-${item}`}
              role="tab"
              aria-selected={on}
              aria-controls="detail-panel"
              tabIndex={on ? 0 : -1}
              title={`${DETAIL_TAB_LABEL[item]} (Ctrl+${index + 1})`}
              className={cx(
                '-mb-px flex min-w-0 flex-1 cursor-pointer items-center justify-center gap-1.5 border-b-2 px-1 pt-1 pb-1.5 font-display text-[10.5px] tracking-[0.16em] transition-colors',
                on ? 'border-phosphor text-phosphor' : 'border-transparent text-muted hover:text-fg',
              )}
              onClick={() => onTab(item)}
            >
              <Icon name={TAB_ICON[item]} size={13} />
              <span className="truncate @max-[700px]:sr-only">{DETAIL_TAB_LABEL[item]}</span>
              {count > 0 && (
                <span className={cx('shrink-0 font-mono text-[9.5px] tracking-normal tabular-nums', item === 'tools' ? 'text-red' : 'text-muted')} title={item === 'tools' ? `${count} failed tool calls` : `${count} subagents`}>
                  {count}
                </span>
              )}
            </button>
          );
        })}
      </div>

      <div
        ref={scroller}
        id="detail-panel"
        role="tabpanel"
        aria-labelledby={`detail-tab-${tab}`}
        className="-mr-2 flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden overflow-y-auto pt-2.5 pr-2 [scrollbar-width:thin]"
      >
        {error && <p className="mb-2 shrink-0 text-red" role="alert">{error}</p>}
        {tab === 'activity' && <ActivityTab session={session} now={now} spans={spans} data={data} pending={pending} />}
        {tab === 'tokens' && <TokensTab session={session} data={data} pending={pending} />}
        {tab === 'cost' && <CostTab data={data} pending={pending} todayCost={todayCost} onShowPrices={onShowPrices} />}
        {tab === 'agents' && <AgentsTab session={session} data={data} pending={pending} />}
        {tab === 'tools' && <ToolsTab data={data} pending={pending} />}
        {tab === 'system' && <SystemTab session={session} system={system} />}
      </div>
    </Panel>
  );
}
