import type { SessionEvent } from '@/lib/events';
import { Panel, cx } from './ui';
import { Chevron } from './icons';

const DOT: Record<SessionEvent['level'], string> = { ok: 'bg-work', info: 'bg-ice', warn: 'bg-amber' };
const TEXT: Record<SessionEvent['level'], string> = { ok: 'text-fg', info: 'text-muted', warn: 'text-amber' };
const clock = (at: number) => new Date(at).toTimeString().slice(0, 8);

/** Sessions starting, finishing a turn and exiting. Folded, it is one line with the latest event. */
export function EventLog({ events, collapsed, onToggle }: { events: SessionEvent[]; collapsed: boolean; onToggle: () => void }) {
  const latest = events[0];
  return (
    <Panel className={cx('flex shrink-0 flex-col py-2', !collapsed && 'max-h-[190px] min-h-[96px]')}>
      <h2 className="flex items-baseline gap-3 font-display text-[11px] font-semibold tracking-[0.3em] text-muted">
        <button className="shrink-0 cursor-pointer tracking-[0.3em] hover:text-fg" onClick={onToggle} aria-expanded={!collapsed}>
          <Chevron open={!collapsed} className="mr-1.5" />EVENTS
        </button>
        <span className="min-w-0 flex-1 truncate font-mono text-[10.5px] font-normal tracking-normal">
          {collapsed && latest && (
            <>
              <span className="mr-2 text-muted tabular-nums">{clock(latest.at)}</span>
              <span className={TEXT[latest.level]}>{latest.message}</span>
            </>
          )}
        </span>
        <em className="shrink-0 font-mono text-[10px] not-italic tracking-[0.06em] text-phosphor-dim">{events.length} logged</em>
      </h2>
      {!collapsed &&
        (events.length === 0 ? (
          <p className="mt-2 text-[11px] text-muted">No events since start. Sessions starting, finishing a turn and exiting appear here.</p>
        ) : (
          <ol className="fade-y mt-1 min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
            {events.map((event, index) => (
              <li key={`${event.at}-${event.id}-${index}`} className="grid grid-cols-[8ch_8px_minmax(0,1fr)] items-center gap-2 border-b border-line/50 py-1 text-[11px]">
                <span className="text-muted tabular-nums">{clock(event.at)}</span>
                <span className={cx('size-2 rounded-full', DOT[event.level])} />
                <span className={cx('truncate', TEXT[event.level])} title={event.message}>{event.message}</span>
              </li>
            ))}
          </ol>
        ))}
    </Panel>
  );
}
