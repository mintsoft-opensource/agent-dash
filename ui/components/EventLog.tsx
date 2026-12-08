import type { SessionEvent } from '@/lib/events';
import { Panel, cx, panelMeta, panelTitle } from './ui';
import { Chevron } from './icons';

const DOT: Record<SessionEvent['level'], string> = { ok: 'bg-work', info: 'bg-ice', warn: 'bg-amber' };
const TEXT: Record<SessionEvent['level'], string> = { ok: 'text-fg', info: 'text-soft', warn: 'text-amber' };
const clock = (at: number) => new Date(at).toTimeString().slice(0, 8);

/** Sessions starting, finishing a turn and exiting. Folded, it is one line with the latest event. */
export function EventLog({ events, collapsed, onToggle }: { events: SessionEvent[]; collapsed: boolean; onToggle: () => void }) {
  const latest = events[0];
  return (
    <Panel className={cx('flex shrink-0 flex-col py-2.5', !collapsed && 'max-h-[190px] min-h-[96px]')}>
      <h2 className="flex items-baseline gap-3">
        <button className={cx(panelTitle, 'shrink-0 cursor-pointer transition-colors duration-150 hover:text-phosphor')} onClick={onToggle} aria-expanded={!collapsed}>
          <Chevron open={!collapsed} className="mr-1.5 text-muted" />Events
        </button>
        <span className="min-w-0 flex-1 truncate text-xs">
          {collapsed && latest && (
            <>
              <span className="num mr-2 text-2xs text-muted">{clock(latest.at)}</span>
              <span className={TEXT[latest.level]}>{latest.message}</span>
            </>
          )}
        </span>
        <span className={cx(panelMeta, 'shrink-0')}>{events.length} logged</span>
      </h2>
      {!collapsed &&
        (events.length === 0 ? (
          <p className="mt-2 text-xs text-muted">No events since start. Sessions starting, finishing a turn and exiting appear here.</p>
        ) : (
          <ol className="fade-y mt-1 min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
            {events.map((event, index) => (
              <li key={`${event.at}-${event.id}-${index}`} className="grid grid-cols-[8ch_6px_minmax(0,1fr)] items-center gap-2.5 py-[3px] text-xs">
                <span className="num text-2xs text-muted">{clock(event.at)}</span>
                <span className={cx('size-1.5 rounded-full', DOT[event.level])} />
                <span className={cx('truncate', TEXT[event.level])} title={event.message}>{event.message}</span>
              </li>
            ))}
          </ol>
        ))}
    </Panel>
  );
}
