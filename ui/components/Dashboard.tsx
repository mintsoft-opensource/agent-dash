'use client';

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { resumeCommand, shortPath } from '@/lib/format';
import { shortcutKey } from '@/lib/keys';
import { AgentLink, copyText, isTauri, type LinkState } from '@/lib/link';
import { arrange, summarize, type SortKey } from '@/lib/sessions';
import { getServerSettings, getSettings, subscribeSettings, updateSettings } from '@/lib/settings';
import type { OpenTarget } from '@/lib/types';
import { EventLog } from './EventLog';
import { ExtensionsView } from './ExtensionsView';
import { SessionDetail } from './SessionDetail';
import { SessionTable } from './SessionTable';
import { SettingsDialog } from './SettingsDialog';
import { StatusStrip } from './StatusStrip';
import { button, cx } from './ui';

type Tab = 'sessions' | 'extensions';

const STATUS_LABEL = { connecting: 'STARTING', online: 'LIVE', offline: 'OFFLINE' } as const;
const LAMP = {
  connecting: 'bg-amber shadow-[0_0_10px_var(--color-amber)] animate-blink',
  online: 'bg-phosphor shadow-[0_0_10px_var(--color-phosphor)] animate-blink',
  offline: 'bg-red shadow-[0_0_12px_var(--color-red)] animate-blink-fast',
} as const;
const DARK_QUERY = '(prefers-color-scheme: dark)';
const EMPTY = 'relative z-2 grid flex-1 place-content-center justify-items-center gap-3 text-center text-sm';
const ICON_BUTTON = cx(button('quiet'), 'px-2 py-[3px] text-sm leading-tight tracking-normal');

function subscribeScheme(listener: () => void) {
  const query = window.matchMedia(DARK_QUERY);
  query.addEventListener('change', listener);
  return () => query.removeEventListener('change', listener);
}

function useLink(link: AgentLink | null): LinkState | null {
  const subscribe = useCallback((listener: () => void) => link?.subscribe(listener) ?? (() => {}), [link]);
  return useSyncExternalStore(subscribe, () => link?.getState() ?? null, () => null);
}

function Clock() {
  const [now, setNow] = useState<string>('');
  useEffect(() => {
    const tick = () => setNow(new Date().toTimeString().slice(0, 8));
    tick();
    const timer = setInterval(tick, 1000);
    return () => clearInterval(timer);
  }, []);
  return <span className="font-display text-lg tracking-[0.08em] text-ice tabular-nums">{now}</span>;
}

export function Dashboard() {
  const [link, setLink] = useState<AgentLink | null>(null);
  const [desktop, setDesktop] = useState<boolean | null>(null);
  const [macChrome, setMacChrome] = useState(false);
  const [tab, setTab] = useState<Tab>('sessions');
  const [showSettings, setShowSettings] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [filter, setFilter] = useState('');
  const [sort, setSort] = useState<SortKey>('started');
  const [reverse, setReverse] = useState(false);
  const [toast, setToast] = useState<{ ok: boolean; message: string } | null>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const extensionFilterRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const inApp = isTauri();
    setDesktop(inApp);
    setMacChrome(inApp && /Mac/i.test(navigator.userAgent));
    if (!inApp) return;
    const local = new AgentLink();
    setLink(local);
    return () => local.close();
  }, []);

  const settings = useSyncExternalStore(subscribeSettings, getSettings, getServerSettings);
  const systemDark = useSyncExternalStore(subscribeScheme, () => window.matchMedia(DARK_QUERY).matches, () => true);
  const colorMode = settings.appearance === 'system' ? (systemDark ? 'dark' : 'light') : settings.appearance;

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = settings.theme;
    root.dataset.mode = colorMode;
    root.classList.toggle('no-scan', !settings.scanlines);
  }, [settings.theme, settings.scanlines, colorMode]);

  useEffect(() => {
    void link?.setInterval(settings.intervalMs).catch(() => {});
  }, [link, settings.intervalMs]);

  const state = useLink(link);
  const snapshot = state?.snapshot ?? null;
  const all = useMemo(() => snapshot?.sessions ?? [], [snapshot]);
  const now = snapshot?.at ?? 0;
  const rows = useMemo(() => arrange(all, filter, sort, reverse), [all, filter, sort, reverse]);
  const summary = useMemo(() => summarize(all), [all]);
  const current = all.find((session) => session.sessionId === selected) ?? null;
  const projectKey = useMemo(() => [...new Set(all.map((session) => session.cwd))].sort().join('|'), [all]);

  useEffect(() => {
    if (selected !== null && snapshot && !all.some((session) => session.sessionId === selected)) setSelected(null);
  }, [selected, all, snapshot]);

  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), 4500);
    return () => clearTimeout(timer);
  }, [toast]);

  const copy = useCallback(async (text: string, label: string) => {
    const ok = await copyText(text);
    setToast(ok ? { ok: true, message: `${label} copied: ${text}` } : { ok: false, message: `Could not copy. ${label}: ${text}` });
  }, []);

  const openIn = useCallback(
    async (sessionId: string, target: OpenTarget) => {
      if (!link) return;
      try {
        await link.open(sessionId, target);
      } catch (reason) {
        setToast({ ok: false, message: String(reason) });
      }
    },
    [link],
  );

  const changeSort = useCallback(
    (key: SortKey) => {
      if (key === sort) setReverse((value) => !value);
      else {
        setSort(key);
        setReverse(false);
      }
    },
    [sort],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (showSettings || document.querySelector('[role="dialog"]')) return;
      const typing = event.target instanceof HTMLInputElement;
      if (event.key === 'Escape') {
        if (typing) (event.target as HTMLInputElement).blur();
        else setSelected(null);
        return;
      }
      if (typing || event.metaKey || event.ctrlKey || event.altKey) return;
      const key = shortcutKey(event);
      if (key === '1') setTab('sessions');
      else if (key === '2') setTab('extensions');
      else if (key === ',') setShowSettings(true);
      else if (key === '/') {
        event.preventDefault();
        (tab === 'sessions' ? filterRef : extensionFilterRef).current?.focus();
      } else if (tab === 'sessions' && (key === 'ArrowDown' || key === 'ArrowUp')) {
        event.preventDefault();
        if (rows.length === 0) return;
        const index = rows.findIndex((session) => session.sessionId === selected);
        const delta = key === 'ArrowDown' ? 1 : -1;
        const next = index < 0 ? (delta > 0 ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, index + delta));
        setSelected(rows[next].sessionId);
      } else if (tab === 'sessions' && current && key === 'c') {
        void copy(resumeCommand(current.sessionId), 'Resume command');
      } else if (tab === 'sessions' && current && key === 't') {
        void openIn(current.sessionId, 'terminal');
      } else if (tab === 'sessions' && current && key === 'o') {
        void openIn(current.sessionId, 'folder');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [showSettings, tab, rows, selected, current, copy, openIn]);

  const status = state?.status ?? 'connecting';

  return (
    <div className="relative flex h-screen flex-col max-[900px]:h-auto max-[900px]:min-h-screen">
      <div className="backdrop" />
      <header
        data-tauri-drag-region
        className={cx(
          'relative z-2 grid grid-cols-[auto_1fr_auto] items-center gap-5 border-b border-line-strong bg-linear-to-b from-phosphor/6 to-transparent px-[18px] py-2.5 max-[900px]:grid-cols-[1fr_auto]',
          macChrome && 'pl-[92px] max-[900px]:pt-[34px] max-[900px]:pl-4',
        )}
      >
        <div className="flex items-center gap-3" data-tauri-drag-region>
          <div className="radar relative size-[34px] overflow-hidden rounded-full border border-line-strong" />
          <div>
            <h1 className="font-display text-lg tracking-[0.3em] text-phosphor [text-shadow:0_0_12px_var(--glow)]">AGENT-GUI</h1>
            <small className="block text-[9px] tracking-[0.4em] text-muted">CLAUDE CODE SESSIONS</small>
          </div>
        </div>
        <nav className="flex gap-1.5 max-[900px]:hidden" data-tauri-drag-region>
          <button className={button(tab === 'sessions' ? 'on' : 'quiet')} onClick={() => setTab('sessions')} title="Sessions (1)">SESSIONS</button>
          <button className={button(tab === 'extensions' ? 'on' : 'quiet')} onClick={() => setTab('extensions')} title="Skills & agents (2)">SKILLS & AGENTS</button>
        </nav>
        <div className="flex items-center gap-[18px]" data-tauri-drag-region>
          <span className="inline-flex items-center gap-2 font-display text-[11px] font-semibold tracking-[0.2em]">
            <i className={cx('size-[9px] rounded-full', LAMP[status])} />
            {STATUS_LABEL[status]}
          </span>
          <Clock />
          <div className="flex gap-1.5">
            <button
              className={ICON_BUTTON}
              onClick={() => updateSettings({ appearance: colorMode === 'dark' ? 'light' : 'dark' })}
              title={colorMode === 'dark' ? 'Switch to light mode' : 'Switch to dark mode'}
              aria-label="Toggle light and dark mode"
            >
              {colorMode === 'dark' ? '☀' : '☾'}
            </button>
            <button className={ICON_BUTTON} onClick={() => setShowSettings(true)} title="Settings (,)" aria-label="Settings">⚙</button>
          </div>
        </div>
      </header>

      {desktop === false && (
        <main className={EMPTY}>
          <p>agent-gui reads Claude Code sessions through the desktop app.</p>
          <p className="text-muted">Run <code>npm run dev</code> from the repository root.</p>
        </main>
      )}

      {desktop && !snapshot && (
        <main className={EMPTY}>
          <p>{status === 'offline' ? 'Could not start.' : 'Reading Claude Code sessions…'}</p>
          {state?.error && <p className="text-muted">{state.error}</p>}
        </main>
      )}

      {snapshot && !snapshot.found && (
        <main className={EMPTY}>
          <p className="font-display text-base tracking-[0.2em] text-amber">CLAUDE CODE NOT FOUND</p>
          <p className="text-muted">No sessions folder in <code>{snapshot.configDir ?? '~/.claude'}</code>. Start Claude Code once, or set <code>CLAUDE_CONFIG_DIR</code>.</p>
        </main>
      )}

      {snapshot && snapshot.found && link && state && tab === 'sessions' && (
        <main className="relative z-2 grid min-h-0 flex-1 grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)] grid-rows-[auto_minmax(0,1fr)] gap-3 px-[18px] py-3 max-[1100px]:grid-cols-1 max-[1100px]:grid-rows-none max-[1100px]:px-4">
          <div className="col-span-full"><StatusStrip summary={summary} /></div>
          <SessionTable
            ref={filterRef}
            sessions={rows}
            total={all.length}
            trends={state.trends}
            now={now}
            sort={sort}
            reverse={reverse}
            filter={filter}
            selected={selected}
            onSort={changeSort}
            onFilter={setFilter}
            onSelect={setSelected}
          />
          <div className={cx('grid min-h-0 gap-3 max-[1100px]:h-[80vh]', current ? 'grid-rows-[minmax(0,1fr)_minmax(90px,150px)]' : 'grid-rows-[minmax(0,1fr)]')}>
            {current && (
              <SessionDetail
                link={link}
                session={current}
                now={now}
                intervalMs={settings.intervalMs}
                onCopyResume={() => void copy(resumeCommand(current.sessionId), 'Resume command')}
                onOpen={(target) => void openIn(current.sessionId, target)}
                onClose={() => setSelected(null)}
              />
            )}
            <EventLog events={state.events} />
          </div>
        </main>
      )}

      {snapshot && snapshot.found && link && tab === 'extensions' && (
        <main className="relative z-2 flex min-h-0 flex-1 flex-col px-[18px] py-3 max-[1100px]:px-4">
          <ExtensionsView ref={extensionFilterRef} link={link} projects={projectKey} onToast={setToast} onCopy={(text, label) => void copy(text, label)} />
        </main>
      )}

      <footer className="relative z-2 flex justify-between gap-3 overflow-hidden border-t border-line px-[18px] pt-1.5 pb-2 text-[10px] tracking-[0.08em] whitespace-nowrap text-muted">
        <span className="truncate">{snapshot?.configDir ? shortPath(snapshot.configDir) : ''}</span>
        <span className="truncate max-[900px]:hidden">1 sessions · 2 skills &amp; agents · ↑↓ select · c copy resume · t terminal · o folder · / filter · , settings</span>
      </footer>

      {showSettings && <SettingsDialog settings={settings} configDir={snapshot?.configDir ?? null} onChange={updateSettings} onClose={() => setShowSettings(false)} />}
      {toast && (
        <div
          className={cx(
            'fixed right-[18px] bottom-[34px] z-70 max-w-[min(520px,calc(100vw-36px))] rounded-md border bg-surface px-3.5 py-2.5 break-words shadow-lg select-text',
            toast.ok ? 'border-phosphor text-phosphor' : 'border-red text-red',
          )}
        >
          {toast.message}
        </div>
      )}
    </div>
  );
}
