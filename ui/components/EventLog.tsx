import type { SessionEvent } from '@/lib/events';
import { Panel, cx } from './ui';

const DOT: Record<SessionEvent['level'], string> = { ok: 'bg-phosphor', info: 'bg-ice', warn: 'bg-amber' };
const TEXT: Record<SessionEvent['level'], string> = { ok: 'text-phosphor', info: 'text-muted', warn: 'text-amber' };

export function EventLog({ events, className }: { events: SessionEvent[]; className?: string }) {
  return (
    <Panel title="EVENTS" meta={`${events.length} logged`} className={cx('flex min-h-0 flex-col', className)}>
      {events.length === 0 ? (
        <p className="text-muted">No events since start. Sessions starting, finishing a turn and exiting appear here.</p>
      ) : (
        <ol className="fade-y -my-2 min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]">
          {events.map((event, index) => (
            <li key={`${event.at}-${event.id}-${index}`} className="grid grid-cols-[8ch_8px_minmax(0,1fr)] items-center gap-2 border-b border-line/50 py-1 text-[11px]">
              <span className="text-muted tabular-nums">{new Date(event.at).toTimeString().slice(0, 8)}</span>
              <span className={cx('size-2 rounded-full', DOT[event.level])} />
              <span className={cx('truncate', TEXT[event.level])} title={event.message}>{event.message}</span>
            </li>
          ))}
        </ol>
      )}
    </Panel>
  );
}
