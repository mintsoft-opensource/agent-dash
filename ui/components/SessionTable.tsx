'use client';

import { forwardRef, useEffect, useRef } from 'react';
import { shortModel, since, tokens, totalTokens, usd } from '@/lib/format';
import type { Trends } from '@/lib/history';
import { TREND_LENGTH } from '@/lib/history';
import { errorWarning, statusLabel, statusTone, type SortKey } from '@/lib/sessions';
import type { Session } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { Sparkline } from './Sparkline';
import { LAMP, STATUS_TEXT } from './status';
import { Panel, cx, fieldInput } from './ui';

const COLUMNS: { key: SortKey | null; label: string; cell: string }[] = [
  { key: 'name', label: 'SESSION', cell: '' },
  { key: 'status', label: 'STATUS', cell: 'w-[18ch]' },
  { key: null, label: 'MODEL', cell: 'w-[11ch] @max-[900px]:hidden' },
  { key: 'context', label: 'CONTEXT', cell: 'w-[12ch] @max-[560px]:hidden' },
  { key: 'activity', label: 'LAST', cell: 'w-[9ch] text-right' },
  { key: null, label: 'ACTIVITY', cell: 'w-[72px] @max-[680px]:hidden' },
  { key: 'tokens', label: 'TOKENS', cell: 'w-[10ch] text-right' },
  { key: 'cost', label: 'COST', cell: 'w-[9ch] text-right @max-[520px]:hidden' },
];
const CELL = 'truncate px-1.5 leading-[26px]';

interface Props {
  sessions: Session[];
  total: number;
  trends: Trends;
  now: number;
  sort: SortKey;
  reverse: boolean;
  filter: string;
  selected: string | null;
  onSort: (key: SortKey) => void;
  onFilter: (value: string) => void;
  onSelect: (id: string | null) => void;
}

export const SessionTable = forwardRef<HTMLInputElement, Props>(function SessionTable(
  { sessions, total, trends, now, sort, reverse, filter, selected, onSort, onFilter, onSelect },
  filterRef,
) {
  const body = useRef<HTMLTableSectionElement>(null);

  useEffect(() => {
    body.current?.querySelector('[data-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [selected]);

  return (
    <Panel title="SESSIONS" meta={filter ? `${sessions.length} of ${total}` : `${total} running`} className="@container flex min-h-0 flex-col">
      <input
        ref={filterRef}
        className={cx(fieldInput, 'mb-2 w-full')}
        placeholder="Filter by name, title, folder, branch or model ( / )"
        value={filter}
        onChange={(event) => onFilter(event.target.value)}
        spellCheck={false}
      />
      <div className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]">
        <table className="w-full table-fixed border-collapse text-[11.5px] tabular-nums">
          <thead className="sticky top-0 z-1 bg-surface">
            <tr>
              <th className="w-[18px]" />
              {COLUMNS.map((column) => (
                <th key={column.label} className={cx(CELL, column.cell, 'border-b border-line-strong text-left font-display text-[10px] font-semibold tracking-[0.2em] text-muted')}>
                  {column.key ? (
                    <button className={cx('cursor-pointer tracking-[0.2em] hover:text-phosphor', sort === column.key && 'text-phosphor')} onClick={() => onSort(column.key!)}>
                      {column.label}
                      {sort === column.key ? (reverse ? ' ▲' : ' ▼') : ''}
                    </button>
                  ) : (
                    column.label
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody ref={body}>
            {sessions.map((session) => {
              const tone = statusTone(session.status);
              const active = session.sessionId === selected;
              const warning = errorWarning(session);
              return (
                <tr
                  key={session.sessionId}
                  data-selected={active}
                  className={cx('cursor-pointer border-b border-phosphor/5', active ? 'bg-phosphor/12 text-phosphor' : 'hover:bg-phosphor/5')}
                  onClick={() => onSelect(active ? null : session.sessionId)}
                >
                  <td className="pl-1.5"><i className={cx('block size-[7px] rounded-full', LAMP[tone])} /></td>
                  <td className={CELL} title={`${session.cwd}${session.title ? `\n${session.title}` : ''}`}>
                    {warning && <span className="mr-1.5 text-red" title={warning} aria-label={warning}>⚠</span>}
                    {session.name}
                    {session.title && <span className="ml-2 text-[10.5px] text-muted">{session.title}</span>}
                  </td>
                  <td className={cx(CELL, STATUS_TEXT[tone])}>
                    {statusLabel(session.status)} <span className="text-muted">{since(session.statusSince, now)}</span>
                  </td>
                  <td className={cx(CELL, 'text-muted @max-[900px]:hidden')}>{shortModel(session.model)}</td>
                  <td className="px-1.5 @max-[560px]:hidden"><ContextGauge session={session} /></td>
                  <td className={cx(CELL, 'text-right')}>{since(session.lastActivity, now)}</td>
                  <td className="px-1.5 text-phosphor @max-[680px]:hidden">
                    <Sparkline values={trends.get(session.sessionId)?.deltas ?? []} floor={1000} width={64} height={14} capacity={TREND_LENGTH} />
                  </td>
                  <td className={cx(CELL, 'text-right')}>{tokens(totalTokens(session.usage))}</td>
                  <td className={cx(CELL, 'text-right @max-[520px]:hidden')}>{usd(session.cost, session.costPartial)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {sessions.length === 0 && (
          <p className="py-6 text-center text-muted">
            {total === 0 ? (
              <>No running Claude Code sessions. Start one with <code>claude</code> in a terminal.</>
            ) : (
              'No session matches the filter.'
            )}
          </p>
        )}
      </div>
    </Panel>
  );
});
