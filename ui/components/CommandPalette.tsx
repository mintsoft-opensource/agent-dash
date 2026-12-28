'use client';

import { useEffect, useMemo, useRef, useState } from 'react';
import { filterCommands, step, type Command } from '@/lib/palette';
import { Kbd, cx, useBackdrop, useReturnFocus } from './ui';

/** Ctrl/Cmd+K: jump to a session, switch tab or run an action by typing a few letters. */
export function CommandPalette({ commands, onClose }: { commands: Command[]; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [index, setIndex] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const shown = useMemo(() => filterCommands(commands, query), [commands, query]);
  const backdrop = useBackdrop(onClose);
  useReturnFocus();
  const active = Math.min(index, Math.max(0, shown.length - 1));

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [active, shown]);

  const run = (command: Command | undefined) => {
    if (!command) return;
    onClose();
    command.run();
  };

  return (
    <div className="fixed inset-0 z-60 grid place-items-start justify-items-center bg-black/50 px-4 pt-[12vh] backdrop-blur-[3px]" {...backdrop}>
      <div className="pop grid w-full max-w-[600px] animate-rise gap-2 rounded-lg p-2.5" role="dialog" aria-modal="true" aria-label="Command palette" onMouseDown={(event) => event.target instanceof HTMLInputElement || event.preventDefault()}>
        <input
          autoFocus
          className="h-10 w-full rounded-md border border-line-strong bg-field px-3.5 text-base outline-none select-text placeholder:text-muted focus:border-phosphor/70 focus:ring-2 focus:ring-phosphor/20"
          placeholder="Jump to a session, switch tab or run an action…"
          aria-label="Search commands"
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          aria-activedescendant={shown[active] ? `palette-${shown[active].id}` : undefined}
          value={query}
          spellCheck={false}
          onChange={(event) => {
            setQuery(event.target.value);
            setIndex(0);
          }}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
              event.preventDefault();
              setIndex(step(active, event.key === 'ArrowDown' ? 1 : -1, shown.length));
            } else if (event.key === 'Enter') {
              event.preventDefault();
              run(shown[active]);
            } else if (event.key === 'Tab') {
              // The field is the only stop in the dialog.
              event.preventDefault();
            } else if (event.key === 'Escape') {
              event.preventDefault();
              onClose();
            }
          }}
        />
        <ul ref={list} id="palette-list" role="listbox" aria-label="Commands" className="max-h-[46vh] overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
          {shown.map((command, row) => (
            <li
              key={command.id}
              id={`palette-${command.id}`}
              role="option"
              aria-selected={row === active}
              className={cx('flex cursor-pointer items-baseline gap-3 rounded-sm px-3 py-1.5 text-sm', row === active ? 'bg-phosphor/12 text-fg inset-ring inset-ring-phosphor/30' : 'text-soft')}
              onPointerMove={() => setIndex(row)}
              onClick={() => run(command)}
            >
              <span className="micro w-[68px] shrink-0">{command.group}</span>
              <span className="min-w-0 flex-1 truncate">{command.label}</span>
              {command.hint && <span className={cx('num shrink-0 text-2xs', command.urgent ? 'text-amber' : 'text-muted')}>{command.hint}</span>}
            </li>
          ))}
          {shown.length === 0 && <li className="px-2.5 py-3 text-center text-xs text-muted">Nothing matches “{query}”.</li>}
        </ul>
        <p className="flex gap-4 border-t border-line px-1 pt-2.5 pb-0.5 text-2xs text-muted">
          <span><Kbd>↑</Kbd> <Kbd>↓</Kbd> move</span>
          <span><Kbd>Enter</Kbd> run</span>
          <span><Kbd>Esc</Kbd> close</span>
        </p>
      </div>
    </div>
  );
}
