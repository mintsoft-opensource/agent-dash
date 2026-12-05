'use client';

import { useEffect, useRef, useState } from 'react';
import { clockTime, shortModel, shortPath, since, tokens, usd } from '@/lib/format';
import type { AgentLink } from '@/lib/link';
import { statusLabel, statusTone } from '@/lib/sessions';
import type { OpenTarget, Session, TimelineEvent, TimelineKind } from '@/lib/types';
import { ContextGauge } from './ContextGauge';
import { STATUS_TEXT } from './status';
import { Panel, Stats, button, cx } from './ui';

const KIND_LABEL: Record<TimelineKind, string> = { prompt: 'YOU', reply: 'AI', tool: 'TOOL', compact: 'SYS' };
const KIND_TEXT: Record<TimelineKind, string> = { prompt: 'text-ice', reply: 'text-fg', tool: 'text-phosphor-dim', compact: 'text-amber' };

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
  const [error, setError] = useState<string | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const stick = useRef(true);
  const id = session.sessionId;

  useEffect(() => {
    let alive = true;
    stick.current = true;
    setEvents([]);
    const load = () =>
      link.timeline(id).then(
        (next) => alive && (setEvents(next), setError(null)),
        (reason) => alive && setError(String(reason)),
      );
    void load();
    const timer = setInterval(load, Math.max(1000, intervalMs));
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link, id, intervalMs]);

  useEffect(() => {
    const node = list.current;
    if (node && stick.current) node.scrollTop = node.scrollHeight;
  }, [events]);

  const tone = statusTone(session.status);
  const usage = session.usage;
  return (
    <Panel
      title={session.title ?? session.name}
      meta={<button className="cursor-pointer hover:text-phosphor" onClick={onClose} title="Close (esc)">✕</button>}
      className="flex min-h-0 flex-col"
    >
      <div className="mb-2 flex flex-wrap gap-1.5">
        <button className={button('on')} onClick={onCopyResume} title="Copy `claude --resume <id>` (c)">COPY RESUME</button>
        <button className={button()} onClick={() => onOpen('terminal')} title="Open a terminal in this folder (t)">TERMINAL</button>
        <button className={button()} onClick={() => onOpen('folder')} title="Show this folder (o)">FOLDER</button>
      </div>
      <Stats
        items={[
          ['STATUS', `${statusLabel(session.status)} · ${since(session.statusSince, now)}`, STATUS_TEXT[tone]],
          ['FOLDER', shortPath(session.cwd)],
          ['BRANCH', session.branch ?? '—'],
          ['MODEL', shortModel(session.model)],
          ['CONTEXT', <ContextGauge key="context" session={session} className="h-[19.5px] w-[120px]" />],
          ['PID', String(session.pid)],
          ['STARTED', clockTime(session.startedAt)],
          ['VERSION', session.version ?? '—'],
          ['PROMPTS · TOOLS', `${session.prompts} · ${session.tools}`],
          ['SUBAGENTS', String(session.subagents)],
          ['IN · OUT', `${tokens(usage.input)} · ${tokens(usage.output)}`],
          ['CACHE R · W', `${tokens(usage.cacheRead)} · ${tokens(usage.cacheWrite5m + usage.cacheWrite1h)}`],
          ['EST. COST', usd(session.cost, session.costPartial)],
        ]}
      />
      <p className="mt-3 mb-1 text-[9px] tracking-[0.3em] text-muted">TIMELINE</p>
      {error && <p className="text-red">{error}</p>}
      {!session.transcript && <p className="text-muted">Waiting for this session&apos;s transcript…</p>}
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
    </Panel>
  );
}
