'use client';

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { budgetLines, budgetNotices, budgetText, worstLevel, type BudgetSeen } from '@/lib/budget';
import type { ExtensionUse } from '@/lib/extensions';
import { agentLabel } from '@/lib/agents';
import { shortPath } from '@/lib/format';
import { shortcutKey } from '@/lib/keys';
import { DETAIL_TABS, DETAIL_TAB_LABEL, LIST_DEFAULT, LIST_MAX, LIST_MIN, TABS, TAB_LABEL, clampListWidth, getLayout, getServerLayout, stepDetailTab, subscribeLayout, toggleCollapsed, updateLayout, type DetailTab, type Tab } from '@/lib/layout';
import { AgentLink, copyText, isTauri, type LinkState } from '@/lib/link';
import type { Command } from '@/lib/palette';
import { activeAgent, agentChips, arrange, byAgent, pickSession, statusLabel, summarize, type SortKey } from '@/lib/sessions';
import { getServerSettings, getSettings, subscribeSettings, updateSettings } from '@/lib/settings';
import type { OpenTarget, Session } from '@/lib/types';
import { localDay, type UsageOverview } from '@/lib/usage';
import { CommandPalette } from './CommandPalette';
import { ErrorBoundary } from './ErrorBoundary';
import { EventLog } from './EventLog';
import { ExtensionsView } from './ExtensionsView';
import { HelpOverlay } from './HelpOverlay';
import { Icon, Logo, Wordmark, type IconName } from './icons';
import { RecentList } from './RecentList';
import { SessionDetail } from './SessionDetail';
import { SessionList } from './SessionList';
import { SettingsDialog, type SettingsSection } from './SettingsDialog';
import { StatusStrip } from './StatusStrip';
import { SystemView } from './SystemView';
import { Toasts, useToasts } from './Toasts';
import { UsageView } from './UsageView';
import { Kbd, Panel, button, cx } from './ui';

const STATUS_LABEL = { connecting: 'STARTING', online: 'LIVE', offline: 'OFFLINE' } as const;
const LAMP = {
  connecting: 'bg-amber shadow-[0_0_10px_var(--color-amber)] animate-blink',
  online: 'bg-phosphor shadow-[0_0_10px_var(--color-phosphor)] animate-blink',
  offline: 'bg-red shadow-[0_0_12px_var(--color-red)] animate-blink-fast',
} as const;
const DARK_QUERY = '(prefers-color-scheme: dark)';
/** Below this the session list folds to a strip of status lamps. At 900px it still shows at its own width. */
const NARROW_QUERY = '(max-width: 880px)';
const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';
const COMPACT_LIST = 66;
const EMPTY = 'relative z-2 grid flex-1 place-content-center justify-items-center gap-3 text-center text-sm';
const ICON_BUTTON = cx(button('quiet'), 'grid place-items-center px-2 py-[5px] tracking-normal');
const MAIN = 'relative z-2 flex min-h-0 flex-1 flex-col gap-3 px-[18px] py-3 max-[900px]:px-3';
const SHORT_TAB: Record<Tab, string> = { sessions: 'SESSIONS', extensions: 'SKILLS', usage: 'USAGE', system: 'SYSTEM' };
const TAB_ICON: Record<Tab, IconName> = { sessions: 'sessions', extensions: 'skills', usage: 'usage', system: 'system' };

function useMedia(query: string, fallback: boolean): boolean {
  const subscribe = useCallback(
    (listener: () => void) => {
      const media = window.matchMedia(query);
      media.addEventListener('change', listener);
      return () => media.removeEventListener('change', listener);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches, () => fallback);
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
  return <span className="font-display text-lg tracking-[0.08em] text-ice tabular-nums max-[1000px]:hidden">{now}</span>;
}

/** The drag handle between the session list and the detail area. Arrow keys resize it too; a double click resets it. */
function Splitter({ width, onChange, onCommit }: { width: number; onChange: (width: number) => void; onCommit: (width: number) => void }) {
  const drag = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize the session list"
      aria-valuenow={width}
      aria-valuemin={LIST_MIN}
      aria-valuemax={LIST_MAX}
      tabIndex={0}
      title="Drag to resize · double-click to reset"
      className="group relative w-3 shrink-0 cursor-col-resize touch-none outline-none"
      onPointerDown={(event) => {
        drag.current = { x: event.clientX, width };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        if (drag.current) onChange(clampListWidth(drag.current.width + event.clientX - drag.current.x));
      }}
      onPointerUp={() => {
        if (!drag.current) return;
        drag.current = null;
        onCommit(width);
      }}
      onDoubleClick={() => onCommit(LIST_DEFAULT)}
      onKeyDown={(event) => {
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
        event.preventDefault();
        onCommit(clampListWidth(width + (event.key === 'ArrowRight' ? 16 : -16)));
      }}
    >
      <i className="absolute inset-y-3 left-1/2 w-px -translate-x-1/2 bg-line transition-colors group-hover:w-[2px] group-hover:bg-phosphor group-focus-visible:w-[2px] group-focus-visible:bg-phosphor" />
    </div>
  );
}

export function Dashboard() {
  const [link, setLink] = useState<AgentLink | null>(null);
  const [desktop, setDesktop] = useState<boolean | null>(null);
  const [mac, setMac] = useState(false);
  const [dialog, setDialog] = useState<'settings' | 'palette' | 'help' | null>(null);
  const [settingsStart, setSettingsStart] = useState<SettingsSection>('general');
  const [filter, setFilter] = useState('');
  const [dragWidth, setDragWidth] = useState<number | null>(null);
  const [overview, setOverview] = useState<UsageOverview | null>(null);
  const [uses, setUses] = useState<ExtensionUse[] | null>(null);
  const { toasts, push, dismiss } = useToasts();
  const filterRef = useRef<HTMLInputElement>(null);
  const extensionFilterRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const inApp = isTauri();
    setDesktop(inApp);
    setMac(/Mac/i.test(navigator.userAgent));
    if (!inApp) return;
    const local = new AgentLink();
    setLink(local);
    return () => local.close();
  }, []);

  const settings = useSyncExternalStore(subscribeSettings, getSettings, getServerSettings);
  const layout = useSyncExternalStore(subscribeLayout, getLayout, getServerLayout);
  const systemDark = useMedia(DARK_QUERY, true);
  const narrow = useMedia(NARROW_QUERY, false);
  const systemReducedMotion = useMedia(REDUCED_MOTION_QUERY, false);
  const budgetSeen = useRef<BudgetSeen>({});
  const colorMode = settings.appearance === 'system' ? (systemDark ? 'dark' : 'light') : settings.appearance;
  const { tab, selected, sort, reverse, collapsed, detailTab, agentFilter } = layout;
  const setTab = useCallback((next: Tab) => updateLayout({ tab: next }), []);
  const setDetailTab = useCallback((next: DetailTab) => updateLayout({ detailTab: next }), []);
  const select = useCallback((id: string | null) => updateLayout({ selected: id }), []);
  const toggle = useCallback((id: string) => updateLayout({ collapsed: toggleCollapsed(getLayout().collapsed, id) }), []);

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = settings.theme;
    root.dataset.mode = colorMode;
    root.dataset.density = settings.density;
    root.dataset.accent = settings.accent;
    root.dataset.motion = settings.reduceMotion || systemReducedMotion ? 'reduce' : 'full';
    root.classList.toggle('no-scan', !settings.scanlines);
  }, [settings.theme, settings.scanlines, settings.density, settings.accent, settings.reduceMotion, systemReducedMotion, colorMode]);

  useEffect(() => {
    void link?.setZoom(settings.fontScale).catch(() => {});
  }, [link, settings.fontScale]);

  useEffect(() => {
    void link?.setInterval(settings.intervalMs).catch(() => {});
  }, [link, settings.intervalMs]);

  useEffect(() => {
    void link?.setSystemSampling(settings.systemSampling).catch(() => {});
  }, [link, settings.systemSampling]);

  const state = useLink(link);
  const snapshot = state?.snapshot ?? null;
  const all = useMemo(() => snapshot?.sessions ?? [], [snapshot]);
  const now = snapshot?.at ?? 0;
  const chips = useMemo(() => agentChips(snapshot?.providers ?? [], all.length), [snapshot, all.length]);
  const agent = activeAgent(agentFilter, chips);
  const rows = useMemo(() => arrange(byAgent(all, agent), filter, sort, reverse), [all, agent, filter, sort, reverse]);
  const summary = useMemo(() => summarize(all), [all]);
  const current = all.find((session) => session.key === selected) ?? null;
  const projectKey = useMemo(() => [...new Set(all.map((session) => session.cwd))].sort().join('|'), [all]);
  const runningKey = useMemo(() => all.map((session) => session.key).sort().join('|'), [all]);

  // The chosen agent has no chip any more (switched off, or only one agent is left): back to All.
  useEffect(() => {
    if (snapshot && agentFilter !== null && agent === null) updateLayout({ agentFilter: null });
  }, [snapshot, agentFilter, agent]);

  // Nothing selected, or the selected session ended: show the first one that needs input, else the latest active one.
  useEffect(() => {
    if (!snapshot || all.some((session) => session.key === selected)) return;
    const next = pickSession(rows.length ? rows : all);
    if (next !== selected) select(next);
  }, [snapshot, all, rows, selected, select]);

  // Today's totals for the strip come from the usage index, which keeps reading in the background.
  useEffect(() => {
    if (!link) return;
    let alive = true;
    const load = () => link.usage.overview().then((next) => alive && setOverview(next), () => {});
    void load();
    const timer = setInterval(load, 15_000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link]);

  useEffect(() => {
    if (!link || tab !== 'extensions') return;
    let alive = true;
    const load = () => link.toolUses().then((next) => alive && setUses(next), () => {});
    void load();
    const timer = setInterval(load, 30_000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link, tab]);

  // A session picked in the tray menu.
  const focus = state?.focus ?? null;
  useEffect(() => {
    if (focus) updateLayout({ tab: 'sessions', selected: focus.key });
  }, [focus]);

  const budget = useMemo(() => budgetLines(overview, settings, localDay(new Date(now || Date.now()))), [overview, settings, now]);
  const budgetTone = worstLevel(budget);
  useEffect(() => {
    const next = budgetNotices(budgetSeen.current, budget);
    budgetSeen.current = next.seen;
    link?.announce(next.notices);
  }, [link, budget]);

  const copy = useCallback(
    async (text: string, label: string) => {
      const ok = await copyText(text);
      push(ok ? { ok: true, message: `${label} copied: ${text.length > 160 ? `${text.slice(0, 160)}…` : text}` } : { ok: false, message: `Could not copy. ${label}: ${text}` });
    },
    [push],
  );

  /** Copies the session's resume command, or says that its tool has none. */
  const copyResume = useCallback(
    (session: Session) => {
      if (session.resumeCommand) void copy(session.resumeCommand, 'Resume command');
      else push({ ok: false, message: `${agentLabel(session.agent)} has no resume command.` });
    },
    [copy, push],
  );

  const openIn = useCallback(
    async (key: string, target: OpenTarget) => {
      if (!link) return;
      try {
        await link.open(key, target);
      } catch (reason) {
        push({ ok: false, message: String(reason) });
      }
    },
    [link, push],
  );

  const pausedUntil = state?.pausedUntil ?? 0;
  const paused = pausedUntil > (now || Date.now());
  const commands = useMemo<Command[]>(() => {
    const list: Command[] = all.map((session) => ({
      id: `session-${session.key}`,
      group: 'Session',
      label: `${session.name}${session.title ? ` — ${session.title}` : ''}`,
      hint: statusLabel(session.status),
      keywords: `${session.cwd} ${session.branch ?? ''} ${session.model ?? ''} ${session.agent} ${agentLabel(session.agent)}`,
      run: () => updateLayout({ tab: 'sessions', selected: session.key }),
    }));
    TABS.forEach((item, index) => list.push({ id: `tab-${item}`, group: 'Go to', label: TAB_LABEL[item].toLowerCase().replace(/^./, (letter) => letter.toUpperCase()), hint: String(index + 1), run: () => setTab(item) }));
    if (current) {
      DETAIL_TABS.forEach((item, index) =>
        list.push({ id: `detail-${item}`, group: 'Go to', label: `Session detail: ${DETAIL_TAB_LABEL[item].toLowerCase()}`, hint: `Ctrl ${index + 1}`, keywords: 'tab', run: () => updateLayout({ tab: 'sessions', detailTab: item }) }),
      );
      if (current.resumeCommand) {
        const command = current.resumeCommand;
        list.push({ id: 'copy-resume', group: 'Action', label: `Copy resume command of ${current.name}`, hint: 'c', keywords: `resume continue ${command}`, run: () => void copy(command, 'Resume command') });
      }
      list.push(
        { id: 'open-terminal', group: 'Action', label: `Open a terminal in ${current.name}`, hint: 't', keywords: 'shell folder', run: () => void openIn(current.key, 'terminal') },
        { id: 'open-folder', group: 'Action', label: `Show the folder of ${current.name}`, hint: 'o', keywords: 'explorer finder files', run: () => void openIn(current.key, 'folder') },
      );
    }
    list.push(
      { id: 'settings', group: 'Action', label: 'Open settings', hint: ',', keywords: 'preferences theme notifications', run: () => setDialog('settings') },
      { id: 'mode', group: 'Action', label: `Switch to ${colorMode === 'dark' ? 'light' : 'dark'} mode`, keywords: 'appearance theme', run: () => updateSettings({ appearance: colorMode === 'dark' ? 'light' : 'dark' }) },
      { id: 'usage-refresh', group: 'Action', label: 'Read new usage into the index now', keywords: 'refresh usage cost tokens', run: () => void link?.usage.refresh().then(() => push({ ok: true, message: 'Usage index is reading new transcript data.' }), (reason) => push({ ok: false, message: String(reason) })) },
      { id: 'pause', group: 'Action', label: paused ? 'Resume notifications' : 'Pause notifications for 1 hour', keywords: 'mute quiet silence', run: () => void link?.pauseNotifications(paused ? 0 : 60).then((until) => push({ ok: true, message: until ? 'Notifications are paused for an hour.' : 'Notifications are on again.' }), (reason) => push({ ok: false, message: String(reason) })) },
      { id: 'events', group: 'Action', label: `${collapsed.includes('events') ? 'Show' : 'Fold'} the events log`, keywords: 'log history', run: () => toggle('events') },
      { id: 'help', group: 'Action', label: 'Show keyboard shortcuts', hint: '?', keywords: 'help keys', run: () => setDialog('help') },
    );
    return list;
  }, [all, current, colorMode, collapsed, paused, link, copy, openIn, push, setTab, toggle]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.altKey && shortcutKey(event) === 'k') {
        event.preventDefault();
        setDialog((open) => (open === 'palette' ? null : open === null ? 'palette' : open));
        return;
      }
      if (dialog || document.querySelector('[role="dialog"]')) return;
      const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement || event.target instanceof HTMLTextAreaElement;
      if (event.key === 'Escape') {
        if (typing) (event.target as HTMLElement).blur();
        return;
      }
      if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && tab === 'sessions' && current) {
        const at = ['1', '2', '3', '4', '5', '6'].indexOf(shortcutKey(event));
        if (at >= 0) {
          event.preventDefault();
          setDetailTab(DETAIL_TABS[at]);
        }
        return;
      }
      if (typing || event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.key === '?') {
        setDialog('help');
        return;
      }
      const key = shortcutKey(event);
      const index = ['1', '2', '3', '4'].indexOf(key);
      if (index >= 0) setTab(TABS[index]);
      else if (key === ',') setDialog('settings');
      else if (key === '/') {
        event.preventDefault();
        (tab === 'extensions' ? extensionFilterRef : filterRef).current?.focus();
      } else if (tab === 'sessions' && (key === 'ArrowDown' || key === 'ArrowUp')) {
        event.preventDefault();
        if (rows.length === 0) return;
        const at = rows.findIndex((session) => session.key === selected);
        const delta = key === 'ArrowDown' ? 1 : -1;
        select(rows[at < 0 ? (delta > 0 ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, at + delta))].key);
      } else if (tab === 'sessions' && current && (key === '[' || key === ']')) setDetailTab(stepDetailTab(getLayout().detailTab, key === ']' ? 1 : -1));
      else if (tab === 'sessions' && current && key === 'c') copyResume(current);
      else if (tab === 'sessions' && current && key === 't') void openIn(current.key, 'terminal');
      else if (tab === 'sessions' && current && key === 'o') void openIn(current.key, 'folder');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [dialog, tab, rows, selected, current, copyResume, openIn, select, setTab, setDetailTab]);

  const status = state?.status ?? 'connecting';
  const ready = snapshot && snapshot.found && link && state;
  const listWidth = narrow ? COMPACT_LIST : (dragWidth ?? layout.listWidth);
  const recentFolded = collapsed.includes('recent');

  return (
    <div className="relative flex h-screen flex-col">
      <div className="backdrop" />
      <header
        data-tauri-drag-region
        className={cx(
          'relative z-2 flex items-center gap-4 border-b border-line-strong bg-linear-to-b from-phosphor/6 to-transparent px-[18px] py-2.5 max-[900px]:gap-2.5 max-[900px]:px-3',
          desktop && mac && 'pl-[92px]',
        )}
      >
        <div className="flex shrink-0 items-center gap-3" data-tauri-drag-region>
          <Logo className="size-[34px] shrink-0 [filter:drop-shadow(0_0_6px_var(--glow))]" />
          <div className="max-[1000px]:hidden">
            <h1 className="text-phosphor [filter:drop-shadow(0_0_5px_var(--glow))]"><Wordmark className="block h-[15px] w-auto" /></h1>
            <small className="mt-[3px] block text-[9px] tracking-[0.4em] text-muted">AGENT SESSIONS</small>
          </div>
        </div>
        <nav className="flex min-w-0 gap-1.5" data-tauri-drag-region aria-label="Views">
          {TABS.map((item, index) => (
            <button key={item} className={cx(button(tab === item ? 'on' : 'quiet'), 'flex items-center gap-1.5 whitespace-nowrap max-[900px]:px-2')} onClick={() => setTab(item)} aria-current={tab === item ? 'page' : undefined} title={`${TAB_LABEL[item]} (${index + 1})`}>
              <Icon name={TAB_ICON[item]} size={14} className="max-[760px]:hidden" />
              <span className="max-[1180px]:hidden">{TAB_LABEL[item]}</span>
              <span className="hidden max-[1180px]:inline">{SHORT_TAB[item]}</span>
            </button>
          ))}
        </nav>
        <button
          className="ml-auto flex min-w-0 shrink items-center gap-2 rounded-[5px] border border-line bg-field px-2.5 py-[5px] text-[11px] text-muted hover:border-phosphor hover:text-fg"
          onClick={() => setDialog('palette')}
          title="Jump to a session, switch tab or run an action"
          aria-label="Open the command palette"
        >
          <Icon name="search" size={13} />
          <span className="truncate max-[760px]:hidden">Search or run…</span>
          <span className="flex shrink-0 gap-1"><Kbd>{mac ? '⌘' : 'Ctrl'}</Kbd><Kbd>K</Kbd></span>
        </button>
        <div className="flex shrink-0 items-center gap-[18px] max-[900px]:gap-2.5" data-tauri-drag-region>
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
              <Icon name={colorMode === 'dark' ? 'sun' : 'moon'} size={15} />
            </button>
            <button className={ICON_BUTTON} onClick={() => setDialog('help')} title="Keyboard shortcuts (?)" aria-label="Keyboard shortcuts"><Icon name="keyboard" size={15} /></button>
            <button className={ICON_BUTTON} onClick={() => setDialog('settings')} title="Settings (,)" aria-label="Settings"><Icon name="settings" size={15} /></button>
          </div>
        </div>
      </header>

      {desktop === false && (
        <main className={EMPTY}>
          <p>AGENT-DASH reads agent sessions through the desktop app.</p>
          <p className="text-muted">Run <code>npm run dev</code> from the repository root.</p>
        </main>
      )}

      {desktop && !snapshot && (
        <main className={EMPTY}>
          <p>{status === 'offline' ? 'Could not start.' : 'Reading agent sessions…'}</p>
          {state?.error && <p className="text-red">{state.error}</p>}
        </main>
      )}

      {snapshot && !snapshot.found && (
        <main className={EMPTY}>
          <p className="font-display text-base tracking-[0.2em] text-amber">NO AGENT DATA FOUND</p>
          <p className="max-w-[520px] text-muted">
            None of the agent CLIs that are switched on has a data folder on this computer. Run one of them once, or check which ones are on in Settings → AGENTS. Claude Code&apos;s folder is chosen in Settings → DATA.
          </p>
          <button className={button('plain')} onClick={() => { setSettingsStart('agents'); setDialog('settings'); }}>OPEN SETTINGS</button>
        </main>
      )}

      {ready && tab === 'sessions' && (
        <main className={MAIN}>
          <StatusStrip summary={summary} overview={overview} system={settings.systemSampling && settings.systemStrip ? state.system : null} budgetTone={budgetTone} budgetTitle={budget.length ? `${budget.map(budgetText).join(' · ')}. Estimate at API list prices.` : undefined} muted={paused ? 'paused' : null} />
          <div className="flex min-h-0 flex-1">
            <aside className="flex min-h-0 min-w-0 shrink-0 flex-col gap-3 overflow-hidden" style={{ width: listWidth }} aria-label="Sessions">
              <SessionList
                ref={filterRef}
                sessions={rows}
                total={all.length}
                tapes={state.tapes}
                now={now}
                sort={sort}
                reverse={reverse}
                filter={filter}
                chips={chips}
                agent={agent}
                selected={selected}
                compact={narrow}
                fill={narrow || recentFolded}
                onSort={(key: SortKey) => updateLayout({ sort: key })}
                onReverse={() => updateLayout({ reverse: !reverse })}
                onFilter={setFilter}
                onAgent={(next) => updateLayout({ agentFilter: next })}
                onSelect={select}
              />
              {!narrow && (
                <ErrorBoundary name="The recent list">
                  <RecentList link={link} filter={filter} runningKey={runningKey} now={now} collapsed={recentFolded} onToggle={() => toggle('recent')} onCopy={(text, label) => void copy(text, label)} onError={(message) => push({ ok: false, message })} />
                </ErrorBoundary>
              )}
            </aside>
            {narrow ? (
              <div className="w-2.5 shrink-0" />
            ) : (
              <Splitter
                width={listWidth}
                onChange={setDragWidth}
                onCommit={(width) => {
                  setDragWidth(null);
                  updateLayout({ listWidth: width });
                }}
              />
            )}
            <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
              <ErrorBoundary name="The session detail">
                {current ? (
                  <SessionDetail
                    link={link}
                    session={current}
                    now={now}
                    intervalMs={settings.intervalMs}
                    spans={state.tapes.get(current.key) ?? []}
                    system={settings.systemSampling ? state.system : null}
                    tab={detailTab}
                    onTab={setDetailTab}
                    todayCost={overview?.today.cost ?? null}
                    onShowPrices={() => {
                      setSettingsStart('data');
                      setDialog('settings');
                    }}
                    onCopyResume={() => copyResume(current)}
                    onOpen={(target) => void openIn(current.key, target)}
                  />
                ) : (
                  <Panel className="grid min-h-0 flex-1 place-content-center justify-items-center gap-2 text-center">
                    <p className="font-display text-base tracking-[0.2em] text-muted">NO RUNNING SESSIONS</p>
                    <p className="max-w-[420px] text-[11.5px] text-muted">
                      Start an agent CLI in a terminal and its session appears here within a refresh. Sessions that ended are in RECENT on the left: open one and copy its resume command.
                    </p>
                  </Panel>
                )}
              </ErrorBoundary>
              <EventLog events={state.events} collapsed={collapsed.includes('events')} onToggle={() => toggle('events')} />
            </div>
          </div>
        </main>
      )}

      {ready && tab === 'extensions' && (
        <main className={MAIN}>
          <ErrorBoundary name="The skills view">
            <ExtensionsView ref={extensionFilterRef} link={link} projects={projectKey} uses={uses} onToast={push} onCopy={(text, label) => void copy(text, label)} />
          </ErrorBoundary>
        </main>
      )}

      {ready && tab === 'usage' && (
        <main className={MAIN}>
          <ErrorBoundary name="The usage view">
            <UsageView api={link.usage} onToast={push} onCopy={(text, label) => void copy(text, label)} />
          </ErrorBoundary>
        </main>
      )}

      {ready && tab === 'system' && (
        <main className={MAIN}>
          <ErrorBoundary name="The system view">
            <SystemView history={settings.systemSampling ? state.system : []} sessions={all} intervalMs={settings.intervalMs} />
          </ErrorBoundary>
        </main>
      )}

      <footer className="relative z-2 flex items-center justify-between gap-3 overflow-hidden border-t border-line px-[18px] pt-1.5 pb-2 text-[10px] tracking-[0.06em] whitespace-nowrap text-muted">
        <span className="truncate">{snapshot?.configDir ? shortPath(snapshot.configDir) : ''}</span>
        <span className="flex shrink-0 items-center gap-3 max-[900px]:hidden">
          <span><Kbd>1</Kbd>–<Kbd>4</Kbd> views</span>
          <span><Kbd>↑</Kbd> <Kbd>↓</Kbd> select</span>
          <span><Kbd>c</Kbd> copy resume</span>
          <span><Kbd>t</Kbd> terminal</span>
          <span><Kbd>o</Kbd> folder</span>
          <span><Kbd>/</Kbd> filter</span>
          <span><Kbd>{mac ? '⌘' : 'Ctrl'}</Kbd> <Kbd>K</Kbd> commands</span>
          <span><Kbd>?</Kbd> shortcuts</span>
        </span>
      </footer>

      {dialog === 'settings' && <SettingsDialog link={link} providers={snapshot?.providers ?? null} settings={settings} overview={overview} pausedUntil={pausedUntil} onChange={updateSettings} onToast={push} start={settingsStart} onClose={() => { setDialog(null); setSettingsStart('general'); }} />}
      {dialog === 'palette' && <CommandPalette commands={commands} onClose={() => setDialog(null)} />}
      {dialog === 'help' && <HelpOverlay onClose={() => setDialog(null)} />}
      <Toasts toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}
