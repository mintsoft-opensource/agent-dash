'use client';

import { useEffect, useMemo, useRef, useState } from 'react';
import { CHIPS, groupTurns, matchesChips, turnSummary, type Chip, type Turn } from '@/lib/timeline';
import type { TimelineEvent, TimelineKind } from '@/lib/types';
import { MiddleEllipsis } from './MiddleEllipsis';
import { cx } from './ui';
import { Chevron } from './icons';

const KIND_LABEL: Record<TimelineKind, string> = { prompt: 'YOU', reply: 'AI', tool: 'TOOL', compact: 'SYS', done: 'SYS' };
const KIND_TEXT: Record<TimelineKind, string> = { prompt: 'text-ice', reply: 'text-fg', tool: 'text-muted', compact: 'text-amber', done: 'text-muted' };
const CHIP_LABEL: Record<Chip, string> = { you: 'YOU', ai: 'AI', tool: 'TOOL', err: 'ERR' };
const CHIP_ON: Record<Chip, string> = { you: 'border-ice text-ice', ai: 'border-fg/70 text-fg', tool: 'border-fg/50 text-fg', err: 'border-red text-red' };
const CHIP_BASE = 'cursor-pointer rounded-full border px-2 py-px font-display text-[9.5px] tracking-[0.18em] transition-colors';

const clock = (at: number | null) => (at ? new Date(at).toTimeString().slice(0, 8) : '');

function Row({ event }: { event: TimelineEvent }) {
  const failed = event.error;
  return (
    <li className="grid grid-cols-[8ch_4.5ch_minmax(0,1fr)] gap-2 py-[3px] text-[11px] leading-snug">
      <span className="text-muted tabular-nums">{clock(event.at)}</span>
      <span className={cx('font-display text-[9.5px] leading-[15px] tracking-[0.15em]', failed ? 'text-red' : KIND_TEXT[event.kind])}>{failed ? 'ERR' : KIND_LABEL[event.kind]}</span>
      {event.kind === 'tool' ? (
        <MiddleEllipsis text={event.text} className={failed ? 'text-red' : KIND_TEXT.tool} />
      ) : (
        <span className={cx('break-words', KIND_TEXT[event.kind])}>{event.text}</span>
      )}
    </li>
  );
}

interface Props {
  /** Resets filters and what is expanded when another session is shown. */
  sessionKey: string;
  events: TimelineEvent[];
}

export function Timeline({ sessionKey, events }: Props) {
  const [chips, setChips] = useState<ReadonlySet<Chip>>(new Set());
  const [toggled, setToggled] = useState<ReadonlyMap<number, boolean>>(new Map());
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  useEffect(() => {
    setChips(new Set());
    setToggled(new Map());
    stick.current = true;
  }, [sessionKey]);

  const turns = useMemo(() => groupTurns(events), [events]);
  const filtering = chips.size > 0;
  const shown = useMemo(
    () =>
      turns
        .map((turn) => ({ turn, rows: turn.events.filter((event) => matchesChips(event, chips)), promptHit: !!turn.prompt && matchesChips(turn.prompt, chips) }))
        .filter(({ rows, promptHit }) => !filtering || rows.length > 0 || promptHit),
    [turns, chips, filtering],
  );
  const latest = turns.length ? turns[turns.length - 1].index : -1;
  const isOpen = (turn: Turn) => toggled.get(turn.index) ?? (filtering || turn.index === latest);

  useEffect(() => {
    const node = scroller.current;
    if (node && stick.current) node.scrollTop = node.scrollHeight;
  }, [shown, toggled]);

  const flip = (chip: Chip) =>
    setChips((current) => {
      const next = new Set(current);
      if (!next.delete(chip)) next.add(chip);
      return next;
    });

  return (
    <>
      <div className="flex items-center gap-1.5 pt-2 pb-1" role="group" aria-label="Filter the timeline">
        {CHIPS.map((chip) => (
          <button key={chip} className={cx(CHIP_BASE, chips.has(chip) ? CHIP_ON[chip] : 'border-line text-muted hover:text-fg')} aria-pressed={chips.has(chip)} onClick={() => flip(chip)}>
            {CHIP_LABEL[chip]}
          </button>
        ))}
        <span className="ml-auto text-[10px] text-muted tabular-nums">
          {filtering ? `${shown.length} of ${turns.length} turns` : `${turns.length} turn${turns.length === 1 ? '' : 's'}`}
        </span>
      </div>
      <div
        ref={scroller}
        className="fade-y min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin] select-text"
        onScroll={(event) => {
          const node = event.currentTarget;
          stick.current = node.scrollHeight - node.scrollTop - node.clientHeight < 24;
        }}
      >
        {shown.length === 0 && <p className="py-3 text-center text-muted">{events.length === 0 ? 'Nothing in the timeline yet.' : 'No event matches the selected filters.'}</p>}
        {shown.map(({ turn, rows }) => {
          const open = isOpen(turn);
          return (
            <section key={turn.index} className="border-b border-line/50">
              <button
                className="grid w-full cursor-pointer grid-cols-[1.4ch_8ch_minmax(0,1fr)_auto] items-baseline gap-2 py-[5px] text-left text-[11px] hover:bg-fg/4"
                aria-expanded={open}
                onClick={() => setToggled((current) => new Map(current).set(turn.index, !open))}
                title={turn.prompt?.text}
              >
                <Chevron open={open} className="text-muted" />
                <span className="text-muted tabular-nums">{clock(turn.startedAt)}</span>
                <span className={cx('truncate', turn.prompt ? 'text-ice' : 'text-muted')}>{turn.prompt?.text ?? (turn.index === 0 ? 'Before the first prompt' : 'Earlier part of this turn is out of view')}</span>
                <span className="shrink-0 text-[10.5px] text-muted tabular-nums">
                  {turnSummary({ ...turn, errors: 0 })}
                  {turn.errors > 0 && <span className="text-red"> · {turn.errors} error{turn.errors === 1 ? '' : 's'}</span>}
                </span>
              </button>
              {open && rows.length > 0 && <ol className="mb-1 ml-[0.7ch] border-l border-line pl-[1.3ch]">{rows.map((event, index) => <Row key={index} event={event} />)}</ol>}
            </section>
          );
        })}
      </div>
    </>
  );
}
