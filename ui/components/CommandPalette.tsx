'use client';

import { useEffect, useMemo, useRef, useState } from 'react';
import { filterCommands, step, type Command } from '@/lib/palette';
import { Kbd, cx } from './ui';

/** Ctrl/Cmd+K: jump to a session, switch tab or run an action by typing a few letters. */
export function CommandPalette({ commands, onClose }: { commands: Command[]; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [index, setIndex] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const shown = useMemo(() => filterCommands(commands, query), [commands, query]);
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
    <div className="fixed inset-0 z-60 grid place-items-start justify-items-center bg-black/55 px-4 pt-[12vh] backdrop-blur-[2px]" onClick={onClose}>
      <div className="grid w-full max-w-[600px] gap-2 rounded-[10px] border border-line-strong bg-surface p-3 shadow-2xl shadow-phosphor/10" role="dialog" aria-modal="true" aria-label="Command palette" onClick={(event) => event.stopPropagation()}>
        <input
          autoFocus
          className="w-full rounded-md border border-line bg-field px-3 py-2 text-[13px] outline-none select-text placeholder:text-muted focus:border-phosphor"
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
              className={cx('flex cursor-pointer items-baseline gap-3 rounded-[5px] px-2.5 py-[6px] text-[12px]', row === active ? 'bg-phosphor/14 text-phosphor' : 'hover:bg-fg/5')}
              onPointerMove={() => setIndex(row)}
              onClick={() => run(command)}
            >
              <span className="w-[9ch] shrink-0 text-[9px] tracking-[0.22em] text-muted uppercase">{command.group}</span>
              <span className="min-w-0 flex-1 truncate">{command.label}</span>
              {command.hint && <span className="shrink-0 text-[10px] text-muted">{command.hint}</span>}
            </li>
          ))}
          {shown.length === 0 && <li className="px-2.5 py-3 text-center text-[11.5px] text-muted">Nothing matches “{query}”.</li>}
        </ul>
        <p className="flex gap-3 border-t border-line pt-2 text-[10px] text-muted">
          <span><Kbd>↑</Kbd> <Kbd>↓</Kbd> move</span>
          <span><Kbd>Enter</Kbd> run</span>
          <span><Kbd>Esc</Kbd> close</span>
        </p>
      </div>
    </div>
  );
}
