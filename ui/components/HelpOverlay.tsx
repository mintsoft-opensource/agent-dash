'use client';

import { useEffect } from 'react';
import { Dialog, Kbd, button, caption } from './ui';

export const SHORTCUTS: { group: string; items: [string[], string][] }[] = [
  {
    group: 'Everywhere',
    items: [
      [['Ctrl', 'K'], 'Command palette (⌘K on macOS)'],
      [['1'], 'Sessions'],
      [['2'], 'Skills & agents'],
      [['3'], 'Usage'],
      [['4'], 'System'],
      [['/'], 'Focus the filter'],
      [[','], 'Settings'],
      [['?'], 'This list'],
      [['Esc'], 'Close a dialog, leave a field'],
    ],
  },
  {
    group: 'Sessions',
    items: [
      [['↑', '↓'], 'Select the previous or next session'],
      [['c'], "Copy the session's resume command, for tools that have one"],
      [['t'], 'Open a terminal in the session folder'],
      [['o'], 'Show the session folder'],
      [['Ctrl', '1–6'], 'Detail tab: activity, tokens, cost, agents, tools & files, system'],
      [['[', ']'], 'Previous or next detail tab'],
    ],
  },
];

export function HelpOverlay({ onClose }: { onClose: () => void }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  return (
    <Dialog title="Keyboard shortcuts" wide onClose={onClose}>
      <div className="grid gap-x-6 gap-y-5 sm:grid-cols-2">
        {SHORTCUTS.map((section) => (
          <div key={section.group}>
            <p className={caption}>{section.group}</p>
            <dl className="mt-2 grid gap-2">
              {section.items.map(([keys, text]) => (
                <div key={text} className="flex items-baseline gap-3 text-xs">
                  <dt className="flex w-[76px] shrink-0 gap-1">{keys.map((key) => <Kbd key={key}>{key}</Kbd>)}</dt>
                  <dd className="text-soft">{text}</dd>
                </div>
              ))}
            </dl>
          </div>
        ))}
      </div>
      <div className="mt-1 flex justify-end">
        <button className={button('primary')} onClick={onClose} autoFocus>Close</button>
      </div>
    </Dialog>
  );
}
