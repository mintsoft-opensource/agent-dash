'use client';

import { forwardRef, useEffect, useRef } from 'react';
import { agentLabel, agentShort } from '@/lib/agents';
import { NO_COST, since, usd } from '@/lib/format';
import { SORT_KEYS } from '@/lib/layout';
import { errorWarning, quietText, sessionLabel, sessionLamp, type AgentChip, type SortKey } from '@/lib/sessions';
import type { Tapes } from '@/lib/tape';
import type { Session } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { INFERRED_TITLE, STATUS_TEXT, lamp } from './status';
import { TurnTape } from './TurnTape';
import { Panel, Segmented, cx, fieldInput, iconButton } from './ui';
import { AgentGlyph, Icon } from './icons';

const SORT_LABEL: Record<SortKey, string> = { started: 'Started', status: 'Status', activity: 'Last active', name: 'Name', context: 'Context', tokens: 'Tokens', cost: 'Est. cost' };
/** Below this list width the agent chips show the monogram and the count only (the name is the tooltip), by number of chips. */
const CHIP_NAME: Record<number, string> = { 2: '@max-[190px]:hidden', 3: '@max-[260px]:hidden', 4: '@max-[340px]:hidden', 5: '@max-[420px]:hidden' };
const CHIP_NAME_MANY = '@max-[560px]:hidden';

interface Props {
  sessions: Session[];
  total: number;
  tapes: Tapes;
  now: number;
  sort: SortKey;
  reverse: boolean;
  filter: string;
  /** Agent filter chips; empty when there is only one agent to show. */
  chips: AgentChip[];
  /** The agent chip that is on; null is "All". */
  agent: string | null;
  /** Key of the selected session. */
  selected: string | null;
  /** Narrow windows: only the lamp, the start of the name and the context bar. */
  compact: boolean;
  /** Take the whole column instead of leaving room for the list below. */
  fill: boolean;
  /** Only the sessions that need the user are listed. */
  needing: boolean;
  onSort: (key: SortKey) => void;
  onReverse: () => void;
  onFilter: (value: string) => void;
  onAgent: (agent: string | null) => void;
  onSelect: (key: string) => void;
}

export const SessionList = forwardRef<HTMLInputElement, Props>(function SessionList(
  { sessions, total, tapes, now, sort, reverse, filter, chips, agent, selected, compact, fill, needing, onSort, onReverse, onFilter, onAgent, onSelect },
  filterRef,
) {
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [selected]);

  return (
    <Panel title={compact ? undefined : 'Sessions'} meta={filter || agent !== null || needing ? `${sessions.length} of ${total}` : `${total} running`} className={cx('flex min-h-[92px] flex-col overflow-hidden', fill ? 'flex-1' : 'max-h-[62%] shrink-0', compact ? 'px-1.5 pt-2 pb-2' : 'px-3')}>
      {!compact && (
        <div className="mb-2 grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-1.5">
          <input
            ref={filterRef}
            className={cx(fieldInput, 'min-w-0')}
            placeholder="Filter ( / )"
            aria-label="Filter sessions and recent prompts"
            title="Filter sessions and recent prompts ( / )"
            value={filter}
            onChange={(event) => onFilter(event.target.value)}
            spellCheck={false}
          />
          <select className={cx(fieldInput, 'w-[96px] min-w-0 cursor-pointer px-1.5 text-2xs text-soft')} value={sort} onChange={(event) => onSort(event.target.value as SortKey)} aria-label="Sort sessions by" title="Sort by">
            {SORT_KEYS.map((key) => <option key={key} value={key}>{SORT_LABEL[key]}</option>)}
          </select>
          <button className={iconButton} onClick={onReverse} aria-pressed={reverse} title={reverse ? 'Reversed order' : 'Reverse the order'} aria-label="Reverse the order">
            <Icon name="sort" size={14} className={reverse ? '-scale-y-100 text-phosphor' : undefined} />
          </button>
        </div>
      )}
      {!compact && chips.length > 0 && (
        <div className="@container mb-2 min-w-0">
          <Segmented
            label="Show the sessions of"
            size="sm"
            stretch
            wrap
            value={agent}
            onChange={onAgent}
            items={chips.map((chip) => ({
              value: chip.id,
              title: chip.id === null ? `Every running session: ${chip.count}` : `${agentLabel(chip.id)}: ${chip.count} running`,
              ariaLabel: chip.id === null ? `All, ${chip.count}` : `${agentLabel(chip.id)}, ${chip.count}`,
              label: (
                <>
                  {chip.id !== null && <AgentGlyph agent={chip.id} />}
                  {chip.id === null ? <span>All</span> : <span className={CHIP_NAME[chips.length] ?? CHIP_NAME_MANY}>{agentShort(chip.id)}</span>}
                  <span className="num text-muted">{chip.count}</span>
                </>
              ),
            }))}
          />
        </div>
      )}
      <ul
        ref={list}
        role="listbox"
        aria-label="Running sessions"
        tabIndex={0}
        aria-activedescendant={sessions.some((session) => session.key === selected) ? `session-${selected}` : undefined}
        className="rounded-md outline-none focus-visible:ring-1 focus-visible:ring-phosphor/60 focus-visible:ring-inset min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]"
      >
        {sessions.map((session) => {
          const { tone, hollow } = sessionLamp(session);
          const label = sessionLabel(session);
          const quiet = quietText(session, now);
          const active = session.key === selected;
          const warning = errorWarning(session);
          const spans = tapes.get(session.key) ?? [];
          const lampClass = lamp(tone, hollow);
          const lampTitle = quiet ?? (session.statusInferred ? INFERRED_TITLE : undefined);
          const estimated = quiet ? `\n${quiet}` : session.statusInferred ? `\n${INFERRED_TITLE}` : '';
          const hint = `${agentLabel(session.agent)} · ${session.name} · ${label.text} ${since(label.since, now)}${estimated}${session.title ? `\n${session.title}` : ''}\n${session.cwd}`;
          return (
            <li
              key={session.key}
              id={`session-${session.key}`}
              role="option"
              aria-selected={active}
              className={cx('session-row min-w-0 cursor-pointer overflow-hidden rounded-md pt-2 pb-2.5 transition-colors duration-150', compact ? 'px-1' : 'px-2.5', active ? 'bg-phosphor/10 inset-ring inset-ring-phosphor/30' : 'hover:bg-fg/5')}
              onClick={() => onSelect(session.key)}
              title={hint}
            >
              {compact ? (
                <div className="grid justify-items-center gap-1">
                  <span className="flex items-center gap-1.5">
                    <i className={cx('block size-[7px] rounded-full', lampClass)} />
                    <AgentGlyph agent={session.agent} />
                  </span>
                  <span className={cx('w-full truncate text-center text-2xs font-medium', active ? 'text-phosphor' : 'text-fg')}>{session.name}</span>
                  <ContextGauge session={session} bare className="w-full" />
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-[7px_16px_minmax(0,1fr)_78px] items-center gap-2">
                    <i className={cx('block size-[7px] rounded-full', lampClass)} title={lampTitle} />
                    <AgentGlyph agent={session.agent} />
                    <span className="truncate text-sm font-medium">
                      {warning && <Icon name="warning" label={warning} size={12} className="mr-1.5 text-red" />}
                      {session.name}
                      <span className="ml-1.5 text-2xs font-normal text-muted">{agentShort(session.agent)}</span>
                    </span>
                    <ContextGauge session={session} className="min-w-0 text-2xs" />
                  </div>
                  <div className="mt-1 grid grid-cols-[auto_minmax(0,1fr)_auto] items-baseline gap-2 pl-[15px] text-2xs">
                    <span className={cx('font-medium whitespace-nowrap', STATUS_TEXT[tone])}>
                      {label.text} <span className="num font-normal text-muted">{since(label.since, now)}</span>
                    </span>
                    <span className="truncate text-muted">{session.title ?? ''}</span>
                    <span className="num whitespace-nowrap text-soft" title={session.cost === null ? NO_COST : 'Estimate at API prices'}>{usd(session.cost, session.costPartial)}</span>
                  </div>
                  <div className="mt-1.5 pl-[15px]"><TurnTape spans={spans} now={now} height={3} /></div>
                </>
              )}
            </li>
          );
        })}
      </ul>
      {sessions.length === 0 && !compact && (
        <p className="py-3 text-center text-xs text-muted">{total === 0 ? 'No agent session is running. Start one in a terminal and it shows up here.' : 'No running session matches the filter.'}</p>
      )}
    </Panel>
  );
});
