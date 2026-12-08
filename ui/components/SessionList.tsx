'use client';

import { forwardRef, useEffect, useRef } from 'react';
import { agentLabel, agentShort } from '@/lib/agents';
import { NO_COST, since, usd } from '@/lib/format';
import { SORT_KEYS } from '@/lib/layout';
import { errorWarning, statusLabel, statusTone, type AgentChip, type SortKey } from '@/lib/sessions';
import type { Tapes } from '@/lib/tape';
import type { Session } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { INFERRED_TITLE, STATUS_TEXT, lamp } from './status';
import { TurnTape } from './TurnTape';
import { Panel, button, cx, fieldInput } from './ui';
import { AgentGlyph, Icon } from './icons';

const SORT_LABEL: Record<SortKey, string> = { started: 'started', status: 'status', activity: 'last active', name: 'name', context: 'context', tokens: 'tokens', cost: 'est. cost' };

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
  /** Narrow windows: only the lamp, two letters and the context bar. */
  compact: boolean;
  /** Take the whole column instead of leaving room for the list below. */
  fill: boolean;
  onSort: (key: SortKey) => void;
  onReverse: () => void;
  onFilter: (value: string) => void;
  onAgent: (agent: string | null) => void;
  onSelect: (key: string) => void;
}

export const SessionList = forwardRef<HTMLInputElement, Props>(function SessionList(
  { sessions, total, tapes, now, sort, reverse, filter, chips, agent, selected, compact, fill, onSort, onReverse, onFilter, onAgent, onSelect },
  filterRef,
) {
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [selected]);

  return (
    <Panel title={compact ? undefined : 'SESSIONS'} meta={filter || agent !== null ? `${sessions.length} of ${total}` : `${total} running`} className={cx('flex min-h-[92px] flex-col overflow-hidden', fill ? 'flex-1' : 'max-h-[62%] shrink-0', compact && 'px-1.5 pt-2 pb-2')}>
      {!compact && (
        <div className="mb-2 grid grid-cols-[minmax(0,1fr)_auto_auto] gap-1.5">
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
          <select className={cx(fieldInput, 'w-[12.5ch] min-w-0 cursor-pointer px-1.5 text-[10.5px]')} value={sort} onChange={(event) => onSort(event.target.value as SortKey)} aria-label="Sort sessions by" title="Sort by">
            {SORT_KEYS.map((key) => <option key={key} value={key}>{SORT_LABEL[key]}</option>)}
          </select>
          <button className={cx(fieldInput, 'cursor-pointer px-2 text-muted hover:text-fg')} onClick={onReverse} aria-pressed={reverse} title={reverse ? 'Reversed order' : 'Reverse the order'} aria-label="Reverse the order">
            <Icon name="sort" size={13} className={reverse ? '-scale-y-100 text-phosphor' : undefined} />
          </button>
        </div>
      )}
      {!compact && chips.length > 0 && (
        <div className="mb-2 flex min-w-0 flex-wrap gap-1" role="radiogroup" aria-label="Show the sessions of">
          {chips.map((chip) => {
            const on = chip.id === agent;
            return (
              <button
                key={chip.id ?? 'all'}
                type="button"
                role="radio"
                aria-checked={on}
                className={cx(button(on ? 'on' : 'quiet'), 'flex min-w-0 items-center gap-1 px-1.5 py-[2px] font-mono text-[10.5px] tracking-normal')}
                title={chip.id === null ? `Every running session: ${chip.count}` : `${agentLabel(chip.id)}: ${chip.count} running`}
                onClick={() => onAgent(chip.id)}
              >
                {chip.id !== null && <AgentGlyph agent={chip.id} />}
                <span className="truncate">{chip.id === null ? 'All' : agentShort(chip.id)}</span>
                <span className={cx('tabular-nums', !on && 'text-muted')}>{chip.count}</span>
              </button>
            );
          })}
        </div>
      )}
      <ul ref={list} role="listbox" aria-label="Running sessions" className="min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
        {sessions.map((session) => {
          const tone = statusTone(session.status);
          const active = session.key === selected;
          const warning = errorWarning(session);
          const spans = tapes.get(session.key) ?? [];
          const lampClass = lamp(tone, session.statusInferred);
          const lampTitle = session.statusInferred ? INFERRED_TITLE : undefined;
          const estimated = session.statusInferred ? `\n${INFERRED_TITLE}` : '';
          const hint = `${agentLabel(session.agent)} · ${session.name} · ${statusLabel(session.status)} ${since(session.statusSince, now)}${estimated}${session.title ? `\n${session.title}` : ''}\n${session.cwd}`;
          return (
            <li
              key={session.key}
              role="option"
              aria-selected={active}
              className={cx('min-w-0 cursor-pointer overflow-hidden rounded-[5px] border px-2 pt-1.5 pb-[7px]', active ? 'border-phosphor/55 bg-phosphor/12' : 'border-transparent hover:bg-fg/5')}
              onClick={() => onSelect(session.key)}
              title={hint}
            >
              {compact ? (
                <div className="grid justify-items-center gap-1">
                  <span className="flex items-center gap-1.5">
                    <i className={cx('block size-[7px] rounded-full', lampClass)} />
                    <AgentGlyph agent={session.agent} />
                  </span>
                  <span className={cx('text-[10.5px] leading-none uppercase', active ? 'text-phosphor' : 'text-fg')}>{session.name.slice(0, 2)}</span>
                  <ContextGauge session={session} bare className="w-full" />
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-[7px_16px_minmax(0,1fr)_78px] items-center gap-2">
                    <i className={cx('block size-[7px] rounded-full', lampClass)} title={lampTitle} />
                    <AgentGlyph agent={session.agent} />
                    <span className={cx('truncate text-[12px]', active && 'text-phosphor')}>
                      {warning && <Icon name="warning" label={warning} size={12} className="mr-1.5 text-red" />}
                      {session.name}
                      <span className="ml-1.5 text-[10px] text-muted">{agentShort(session.agent)}</span>
                    </span>
                    <ContextGauge session={session} className="min-w-0 text-[10.5px]" />
                  </div>
                  <div className="mt-[3px] grid grid-cols-[auto_minmax(0,1fr)_auto] items-baseline gap-1.5 pl-[15px] text-[10.5px]">
                    <span className={cx('whitespace-nowrap', STATUS_TEXT[tone])}>
                      {statusLabel(session.status)} <span className="text-muted tabular-nums">{since(session.statusSince, now)}</span>
                    </span>
                    <span className="truncate text-muted">{session.title ?? ''}</span>
                    <span className="whitespace-nowrap tabular-nums" title={session.cost === null ? NO_COST : 'Estimate at API list prices'}>{usd(session.cost, session.costPartial)}</span>
                  </div>
                  <div className="mt-[5px] pl-[15px]"><TurnTape spans={spans} now={now} height={3} /></div>
                </>
              )}
            </li>
          );
        })}
      </ul>
      {sessions.length === 0 && !compact && (
        <p className="py-3 text-center text-[11px] text-muted">{total === 0 ? 'No agent session is running. Start one in a terminal and it shows up here.' : 'No running session matches the filter.'}</p>
      )}
    </Panel>
  );
});
