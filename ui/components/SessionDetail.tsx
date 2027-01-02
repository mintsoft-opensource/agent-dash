'use client';

import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { NO_COST, NO_FOLDER, resumeTitle, sentence, since, tokens, totalTokens, usd } from '@/lib/format';
import { DETAIL_TABS, DETAIL_TAB_LABEL, stepDetailTab, type DetailTab } from '@/lib/layout';
import { agentLabel } from '@/lib/agents';
import { modKey } from '@/lib/keys';
import type { AgentLink } from '@/lib/link';
import { contextGauge, contextTitle, quietText, sessionLabel, sessionLamp, type Level } from '@/lib/sessions';
import type { SystemSample } from '@/lib/system';
import type { Span } from '@/lib/tape';
import type { EndedDetail, OpenTarget, Session, SessionDetailData } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { AgentGlyph, Icon, type IconName } from './icons';
import { ActivityTab, AgentsTab, CostTab, ESTIMATE, SystemTab, TokensTab, ToolsTab } from './SessionTabs';
import { INFERRED_TITLE, STATUS_TEXT, lamp } from './status';
import { Panel, button, caption, cx, segment, segmentTrack } from './ui';

const LEVEL_TEXT: Record<Level, string> = { ok: 'text-fg', warn: 'text-amber', crit: 'text-red' };
const TAB_ICON: Record<DetailTab, IconName> = { activity: 'turn', tokens: 'token', cost: 'cost', agents: 'subagent', tools: 'tool', system: 'cpu' };
const METRIC = 'flex min-w-0 items-center gap-2';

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
  /** An ended session, read once: shown as it is, without refreshing. */
  ended?: EndedDetail;
  /** Leaves an ended session for the running ones. */
  onClose?: () => void;
}

export function SessionDetail({ link, session, now, intervalMs, spans, system, tab, onTab, todayCost, onCopyResume, onOpen, onShowPrices, ended, onClose }: Props) {
  const [polled, setPolled] = useState<SessionDetailData | null>(null);
  const data = ended ?? polled;
  const [error, setError] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const id = session.key;

  useEffect(() => {
    setPolled(null);
    setError(null);
  }, [id]);

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [id, tab]);

  useEffect(() => {
    if (ended) return;
    let alive = true;
    const load = () =>
      link.detail(id).then(
        (next) => {
          if (!alive) return;
          setPolled(next);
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
  }, [link, id, intervalMs, ended]);

  const { tone, hollow } = sessionLamp(session);
  const label = sessionLabel(session);
  const lampTitle = quietText(session, now) ?? (session.statusInferred ? INFERRED_TITLE : undefined);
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
      <header className="flex min-w-0 shrink-0 flex-wrap items-center gap-x-3 gap-y-2">
        <h2 className="flex min-w-0 flex-[1_1_220px] items-center gap-2.5" title={`${agentLabel(session.agent)} session ${session.sessionId}`}>
          <AgentGlyph agent={session.agent} size={20} />
          <span className="max-w-[55%] shrink-0 truncate text-lg font-semibold text-fg">{session.name}</span>
          <span className="shrink-0 rounded-sm bg-fg/6 px-1.5 py-px text-2xs font-medium text-soft">{agentLabel(session.agent)}</span>
          {session.title && <span className="min-w-0 truncate text-sm text-muted" title={session.title}>{session.title}</span>}
        </h2>
        <div className="flex min-w-0 flex-wrap gap-1.5">
          <button className={button('primary')} disabled={!session.resumeCommand} onClick={onCopyResume} title={`${resumeTitle(agentLabel(session.agent), session.resumeCommand)}${session.resumeCommand ? ' (c)' : ''}`}><Icon name="copy" size={13} />Copy resume</button>
          {!ended && <button className={button()} disabled={!session.cwd} onClick={() => onOpen('terminal')} title={session.cwd ? 'Open a terminal in this folder (t)' : NO_FOLDER}><Icon name="terminal" size={13} />Terminal</button>}
          <button className={button()} disabled={!session.cwd} onClick={() => onOpen('folder')} title={!session.cwd ? NO_FOLDER : ended ? 'Show the project folder' : 'Show this folder (o)'}><Icon name="folder" size={13} />Folder</button>
          {onClose && <button className={button()} onClick={onClose} title="Back to the running sessions"><Icon name="close" size={13} />Close</button>}
        </div>
      </header>

      <div className="mt-2.5 flex min-w-0 shrink-0 flex-wrap items-center gap-x-6 gap-y-1.5 text-xs">
        <span className={METRIC}>
          <i className={cx('size-2 shrink-0 rounded-full', lamp(tone, hollow))} title={lampTitle} aria-hidden={!lampTitle} role={lampTitle ? 'img' : undefined} aria-label={lampTitle} />
          <b className={cx('truncate text-sm font-semibold', STATUS_TEXT[tone])}>{sentence(label.text)}</b>
          {ended ? (
            <span className="shrink-0 text-muted"><span className="num">{since(session.statusSince, now)}</span> ago</span>
          ) : (
            <span className="shrink-0 text-muted">for <span className="num">{since(label.since, now)}</span></span>
          )}
        </span>
        <span className={METRIC} title={gauge ? contextTitle(gauge) : 'Context window estimate: no reply read yet'}>
          <span className={caption}>Context</span>
          {gauge ? (
            <>
              <ContextGauge session={session} bare className="w-20 shrink-0" />
              <b className={cx('num font-normal', LEVEL_TEXT[gauge.level])}>{Math.round(gauge.percent)}%</b>
              <span className="num truncate text-muted @max-[560px]:hidden">{tokens(gauge.tokens)} / {tokens(gauge.window)} est.</span>
            </>
          ) : (
            <span className="text-muted">—</span>
          )}
        </span>
        <span className={METRIC} title={session.cost === null ? NO_COST : ESTIMATE}>
          <span className={caption}>Est. cost</span>
          <b className="num font-normal text-fg">{usd(session.cost, session.costPartial)}</b>
          <span className="truncate text-muted @max-[560px]:hidden"><span className="num">{tokens(totalTokens(session.usage))}</span> tokens</span>
        </span>
      </div>

      <div className={cx(segmentTrack, 'mt-3 flex w-full shrink-0')} role="tablist" aria-label="Session detail" onKeyDown={onTabKey}>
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
              title={`${DETAIL_TAB_LABEL[item]} (${modKey()} ${index + 1})`}
              className={cx(segment(on, 'md', true), 'flex-1 px-1')}
              onClick={() => onTab(item)}
            >
              <Icon name={TAB_ICON[item]} size={13} />
              <span className="truncate @max-[700px]:sr-only">{DETAIL_TAB_LABEL[item]}</span>
              {count > 0 && (
                <span className={cx('num shrink-0 text-2xs', item === 'tools' ? 'text-red' : 'text-muted')} title={item === 'tools' ? `${count} failed tool calls` : `${count} subagents`}>
                  {count}{item === 'tools' && <span className="font-sans @max-[820px]:hidden"> failed</span>}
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
        className="-mr-2 flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden overflow-y-auto pt-3 pr-2 [scrollbar-width:thin]"
      >
        {error && <p className="mb-2 shrink-0 text-red" role="alert">{error}</p>}
        {tab === 'activity' && <ActivityTab session={session} now={now} spans={spans} data={data} pending={pending} loading={!error} />}
        {tab === 'tokens' && <TokensTab session={session} data={data} pending={pending} loading={!error} />}
        {tab === 'cost' && <CostTab over={!!ended} data={data} pending={pending} loading={!error} todayCost={todayCost} onShowPrices={onShowPrices} />}
        {tab === 'agents' && <AgentsTab session={session} data={data} pending={pending} loading={!error} />}
        {tab === 'tools' && <ToolsTab cwd={session.cwd} data={data} pending={pending} loading={!error} />}
        {tab === 'system' && <SystemTab session={session} system={system} />}
      </div>
    </Panel>
  );
}
