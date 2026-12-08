'use client';

import { useCallback, useEffect, useState } from 'react';
import { agentLabel } from '@/lib/agents';
import { resumeTitle, since } from '@/lib/format';
import type { AgentLink } from '@/lib/link';
import type { RecentSession } from '@/lib/types';
import { Panel, button, cx } from './ui';
import { MiddleEllipsis } from './MiddleEllipsis';
import { AgentGlyph, Chevron, Icon } from './icons';

const SMALL_BUTTON = cx(button('quiet'), 'flex items-center gap-1 px-2 py-[3px] text-[10px]');

interface Props {
  link: AgentLink;
  /** The shared filter of the left column; matched in Rust against the project path and every prompt. */
  filter: string;
  /** Changes when a session starts or ends, so the list is read again. */
  runningKey: string;
  now: number;
  collapsed: boolean;
  onToggle: () => void;
  onCopy: (text: string, label: string) => void;
  onError: (message: string) => void;
}

/** Sessions that ended, newest first, from the agent CLIs' prompt histories. */
export function RecentList({ link, filter, runningKey, now, collapsed, onToggle, onCopy, onError }: Props) {
  const [rows, setRows] = useState<RecentSession[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);

  const load = useCallback(
    (alive: () => boolean) =>
      link.recent(filter).then(
        (next) => {
          if (!alive()) return;
          setRows(next);
          setError(null);
        },
        (reason) => alive() && setError(String(reason)),
      ),
    [link, filter],
  );

  useEffect(() => {
    if (collapsed) return;
    let alive = true;
    const timer = setTimeout(() => void load(() => alive), 180);
    const again = setInterval(() => void load(() => alive), 30_000);
    return () => {
      alive = false;
      clearTimeout(timer);
      clearInterval(again);
    };
  }, [load, runningKey, collapsed]);

  const count = rows ? `${rows.length}${rows.length === 50 ? '+' : ''} ended` : '';
  return (
    <Panel className={cx('flex min-h-0 flex-col overflow-hidden', collapsed ? 'shrink-0' : 'flex-1')}>
      <h2 className={cx('flex items-baseline justify-between gap-3 font-display text-[11px] font-semibold tracking-[0.3em] text-muted', !collapsed && 'mb-2')}>
        <button className="cursor-pointer tracking-[0.3em] hover:text-fg" onClick={onToggle} aria-expanded={!collapsed}>
          <Chevron open={!collapsed} className="mr-1.5" />RECENT
        </button>
        {!collapsed && <em className="truncate font-mono text-[10px] not-italic tracking-[0.06em] text-phosphor-dim">{filter.trim() ? `${count} · filtered` : count}</em>}
      </h2>
      {!collapsed && (
        <>
          {error && (
            <p className="text-[11px] text-red">
              {error} <button className="cursor-pointer underline decoration-dotted" onClick={() => void load(() => true)}>retry</button>
            </p>
          )}
          {!rows && !error && <p className="text-[11px] text-muted">Reading the prompt history…</p>}
          {rows?.length === 0 && <p className="text-[11px] text-muted">{filter.trim() ? 'No ended session matches the filter.' : 'No ended sessions in the prompt history yet.'}</p>}
          <ul className="min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]" aria-label="Recently ended sessions">
            {rows?.map((row) => {
              const expanded = open === row.key;
              const resume = row.transcript ? row.resumeCommand : null;
              return (
                <li key={row.key} className={cx('min-w-0 overflow-hidden rounded-[5px] border px-2 py-[5px]', expanded ? 'border-line-strong bg-fg/5' : 'border-transparent hover:bg-fg/5')}>
                  <button className="block w-full min-w-0 cursor-pointer text-left" onClick={() => setOpen(expanded ? null : row.key)} aria-expanded={expanded} title={`${agentLabel(row.agent)} · ${row.project}\n${row.prompts} prompt${row.prompts === 1 ? '' : 's'}`}>
                    <span className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-2">
                      <AgentGlyph agent={row.agent} />
                      <span className="truncate text-[11.5px]">{row.name}</span>
                      <span className="text-[10px] whitespace-nowrap text-muted tabular-nums">{since(row.at, now)} ago</span>
                    </span>
                    <span className={cx('mt-px block text-[10.5px] text-muted', expanded ? 'line-clamp-4 break-words select-text' : 'truncate')}>
                      {row.transcript ? (row.title ?? row.prompt) : <span title="The transcript file is gone, so this session can no longer be resumed">— </span>}
                      {!row.transcript && row.prompt}
                    </span>
                    {expanded && row.transcript && row.title && <span className="mt-1 line-clamp-3 block text-[10.5px] break-words text-fg/80 select-text">{row.prompt}</span>}
                    {expanded && <MiddleEllipsis text={row.project} className="mt-1 text-[10px] text-muted" />}
                  </button>
                  {expanded && (
                    <div className="mt-1.5 flex flex-wrap gap-1.5">
                      <button className={SMALL_BUTTON} disabled={!resume} onClick={() => resume && onCopy(resume, 'Resume command')} title={row.transcript ? resumeTitle(agentLabel(row.agent), row.resumeCommand) : 'The transcript file is gone'}><Icon name="copy" size={11} />COPY RESUME</button>
                      <button className={SMALL_BUTTON} onClick={() => void link.openRecent(row.key).catch((reason) => onError(String(reason)))} title="Show the project folder"><Icon name="folder" size={11} />FOLDER</button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </>
      )}
    </Panel>
  );
}
