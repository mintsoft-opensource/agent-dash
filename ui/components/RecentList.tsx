'use client';

import { useCallback, useEffect, useState } from 'react';
import { agentLabel } from '@/lib/agents';
import { NO_FOLDER, resumeTitle, since } from '@/lib/format';
import type { AgentLink } from '@/lib/link';
import type { RecentSession } from '@/lib/types';
import { Panel, SkeletonRows, button, cx, linkButton, panelMeta, panelTitle } from './ui';
import { MiddleEllipsis } from './MiddleEllipsis';
import { AgentGlyph, Chevron, Icon } from './icons';

const SMALL_BUTTON = button('secondary', 'sm');

interface Props {
  link: AgentLink;
  /** The shared filter of the left column; matched in Rust against the project path and every prompt. */
  filter: string;
  /** Changes when a session starts or ends, so the list is read again. */
  runningKey: string;
  now: number;
  collapsed: boolean;
  /** The ended session the detail pane shows, if any. */
  viewing: string | null;
  /** Opens an ended session in the detail pane. */
  onDetail: (key: string) => void;
  onToggle: () => void;
  onCopy: (text: string, label: string) => void;
  onError: (message: string) => void;
}

/** Sessions that ended, newest first, from the agent CLIs' prompt histories. */
export function RecentList({ link, filter, runningKey, now, collapsed, viewing, onDetail, onToggle, onCopy, onError }: Props) {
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
    <Panel className={cx('flex min-h-0 flex-col overflow-hidden px-3', collapsed ? 'shrink-0 pb-3' : 'flex-1')}>
      <h2 className={cx('flex items-baseline justify-between gap-3', !collapsed && 'mb-2')}>
        <button className={cx(panelTitle, 'cursor-pointer transition-colors duration-150 hover:text-phosphor')} onClick={onToggle} aria-expanded={!collapsed}>
          <Chevron open={!collapsed} className="mr-1.5 text-muted" />Recent
        </button>
        {!collapsed && <span className={cx(panelMeta, 'truncate')}>{filter.trim() ? `${count} · filtered` : count}</span>}
      </h2>
      {!collapsed && (
        <>
          {error && (
            <p className="text-xs text-red">
              {error} <button className={linkButton} onClick={() => void load(() => true)}>Retry</button>
            </p>
          )}
          {!rows && !error && <SkeletonRows rows={5} label="Reading the prompt history" />}
          {rows?.length === 0 && <p className="text-xs text-muted">{filter.trim() ? 'No ended session matches the filter.' : 'No ended sessions in the prompt history yet.'}</p>}
          <ul className="min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]" aria-label="Recently ended sessions">
            {rows?.map((row) => {
              const expanded = open === row.key;
              const resume = row.transcript ? row.resumeCommand : null;
              return (
                <li key={row.key} className={cx('min-w-0 overflow-hidden rounded-md px-2.5 py-1.5 transition-colors duration-150', viewing === row.key ? 'bg-phosphor/10' : expanded ? 'bg-fg/6' : 'hover:bg-fg/5')} aria-current={viewing === row.key ? 'true' : undefined}>
                  <button className="block w-full min-w-0 cursor-pointer text-left" onClick={() => setOpen(expanded ? null : row.key)} aria-expanded={expanded} title={`${agentLabel(row.agent)} · ${row.project}\n${row.prompts} prompt${row.prompts === 1 ? '' : 's'}`}>
                    <span className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-2">
                      <AgentGlyph agent={row.agent} />
                      <span className="truncate text-xs font-medium">{row.name}</span>
                      <span className="num text-2xs whitespace-nowrap text-muted">{since(row.at, now)} ago</span>
                    </span>
                    <span className={cx('mt-0.5 block pl-6 text-2xs text-muted', expanded ? 'line-clamp-4 break-words select-text' : 'truncate')}>
                      {row.transcript ? (row.title ?? row.prompt) : <span title="The transcript file is gone, so this session can no longer be resumed">— </span>}
                      {!row.transcript && row.prompt}
                    </span>
                    {expanded && row.transcript && row.title && <span className="mt-1 line-clamp-3 block pl-6 text-2xs break-words text-soft select-text">{row.prompt}</span>}
                    {expanded && row.project && <MiddleEllipsis text={row.project} className="mt-1 pl-6 font-mono text-2xs text-muted" />}
                  </button>
                  {expanded && (
                    <div className="mt-2 mb-0.5 flex flex-wrap gap-1.5 pl-6">
                      <button className={SMALL_BUTTON} disabled={!row.transcript} onClick={() => onDetail(row.key)} title={row.transcript ? 'Show tokens, cost, subagents and tools of this session' : 'The transcript file is gone'}><Icon name="info" size={11} />Details</button>
                      <button className={SMALL_BUTTON} disabled={!resume} onClick={() => resume && onCopy(resume, 'Resume command')} title={row.transcript ? resumeTitle(agentLabel(row.agent), row.resumeCommand) : 'The transcript file is gone'}><Icon name="copy" size={11} />Copy resume</button>
                      <button className={SMALL_BUTTON} disabled={!row.project} onClick={() => void link.openRecent(row.key).catch((reason) => onError(String(reason)))} title={row.project ? 'Show the project folder' : NO_FOLDER}><Icon name="folder" size={11} />Folder</button>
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
