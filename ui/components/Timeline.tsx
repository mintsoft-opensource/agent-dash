'use client';

import { useEffect, useMemo, useRef, useState } from 'react';
import { CHIPS, groupTurns, matchesChips, turnSummary, type Chip, type Turn } from '@/lib/timeline';
import type { TimelineEvent, TimelineKind } from '@/lib/types';
import { MiddleEllipsis } from './MiddleEllipsis';
import { cx } from './ui';
import { Chevron } from './icons';

const KIND_LABEL: Record<TimelineKind, string> = { prompt: 'You', reply: 'AI', tool: 'Tool', compact: 'Sys', done: 'Sys' };
const KIND_TEXT: Record<TimelineKind, string> = { prompt: 'text-ice', reply: 'text-fg', tool: 'text-muted', compact: 'text-amber', done: 'text-muted' };
const CHIP_LABEL: Record<Chip, string> = { you: 'You', ai: 'AI', tool: 'Tool', err: 'Err' };
const CHIP_ON: Record<Chip, string> = { you: 'bg-ice/14 text-ice inset-ring-ice/40', ai: 'bg-fg/10 text-fg inset-ring-fg/30', tool: 'bg-fg/10 text-fg inset-ring-fg/30', err: 'bg-red/12 text-red inset-ring-red/35' };
const CHIP_BASE = 'h-5 cursor-pointer rounded-full px-2.5 text-2xs font-medium inset-ring transition-colors duration-150';

const clock = (at: number | null) => (at ? new Date(at).toTimeString().slice(0, 8) : '');

function Row({ event }: { event: TimelineEvent }) {
  const failed = event.error;
  return (
    <li className="grid grid-cols-[8ch_4.5ch_minmax(0,1fr)] gap-2 py-[3px] text-xs leading-[17px]">
      <span className="text-muted">{clock(event.at)}</span>
      <span className={cx('text-2xs leading-[17px]', failed ? 'text-red' : KIND_TEXT[event.kind])}>{failed ? 'Err' : KIND_LABEL[event.kind]}</span>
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
      <div className="flex items-center gap-1.5 pb-1.5" role="group" aria-label="Filter the timeline">
        {CHIPS.map((chip) => (
          <button key={chip} className={cx(CHIP_BASE, chips.has(chip) ? CHIP_ON[chip] : 'text-muted inset-ring-line-strong hover:bg-fg/6 hover:text-fg')} aria-pressed={chips.has(chip)} onClick={() => flip(chip)}>
            {CHIP_LABEL[chip]}
          </button>
        ))}
        <span className="ml-auto text-2xs text-muted tabular-nums">
          {filtering ? `${shown.length} of ${turns.length} turns` : `${turns.length} turn${turns.length === 1 ? '' : 's'}`}
        </span>
      </div>
      <div
        ref={scroller}
        className="fade-y num min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin] select-text"
        onScroll={(event) => {
          const node = event.currentTarget;
          stick.current = node.scrollHeight - node.scrollTop - node.clientHeight < 24;
        }}
      >
        {shown.length === 0 && <p className="py-3 text-center font-sans text-xs text-muted">{events.length === 0 ? 'Nothing in the timeline yet.' : 'No event matches the selected filters.'}</p>}
        {shown.map(({ turn, rows }) => {
          const open = isOpen(turn);
          return (
            <section key={turn.index} className="border-b border-line">
              <button
                className="grid w-full cursor-pointer grid-cols-[1.4ch_8ch_minmax(0,1fr)_auto] items-baseline gap-2 rounded-sm py-1.5 text-left text-xs transition-colors duration-150 hover:bg-fg/4"
                aria-expanded={open}
                onClick={() => setToggled((current) => new Map(current).set(turn.index, !open))}
                title={turn.prompt?.text}
              >
                <Chevron open={open} className="text-muted" />
                <span className="text-muted">{clock(turn.startedAt)}</span>
                <span className={cx('truncate', turn.prompt ? 'text-ice' : 'text-muted')}>{turn.prompt?.text ?? (turn.index === 0 ? 'Before the first prompt' : 'Earlier part of this turn is out of view')}</span>
                <span className="shrink-0 text-2xs text-muted">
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
