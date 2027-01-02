'use client';

import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from 'react';
import { agentLabel } from '@/lib/agents';
import { sentence, usd } from '@/lib/format';
import { playChime, type AgentLink } from '@/lib/link';
import type { BudgetStatus } from '@/lib/notify';
import { ACCENTS, APPEARANCES, BUDGET_WARN_PERCENTS, DENSITIES, ERROR_STREAKS, FONT_SCALES, INTERVALS, MIN_BUSY_SECONDS, QUIET_MINUTES, THEMES, money, resetSettings, type Settings } from '@/lib/settings';
import type { AppInfo, AppLinkId, PriceRow, ProviderInfo } from '@/lib/types';
import { checkForUpdate, type UpdateCheck } from '@/lib/update';
import { bytesLabel, hourMinute, progressLabel, type UsageOverview, type UsageProgress } from '@/lib/usage';
import { AgentGlyph } from './icons';
import { MiddleEllipsis } from './MiddleEllipsis';
import { PriceTable } from './PriceTable';
import type { ToastInput } from './Toasts';
import { StylePicker } from './StylePicker';
import { Dialog, Segmented, SkeletonRows, Switch, button, cx, dataHead, fieldInput } from './ui';

interface Props {
  link: AgentLink | null;
  /** Every agent CLI the app knows, from the latest snapshot; null before the first one. */
  providers: ProviderInfo[] | null;
  settings: Settings;
  /** Today's and this month's estimated cost, for the budget section. */
  overview: UsageOverview | null;
  /** The budgets as Rust measured them; null until it answered. */
  budget: BudgetStatus | null;
  pausedUntil: number;
  onChange: (patch: Partial<Settings>) => void;
  onToast: (toast: ToastInput) => void;
  onClose: () => void;
  /** The section to open on; General when left out. */
  start?: SettingsSection;
}

const SECTIONS = [
  ['general', 'General'],
  ['appearance', 'Appearance'],
  ['notifications', 'Notifications'],
  ['budget', 'Budget'],
  ['data', 'Data'],
  ['agents', 'Agent CLIs'],
  ['about', 'About'],
] as const;
type SectionId = (typeof SECTIONS)[number][0];
export type SettingsSection = SectionId;

const LINKS: [AppLinkId, string][] = [
  ['repository', 'Repository'],
  ['releases', 'Releases'],
  ['issues', 'Issues'],
];
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
const PATH = 'min-w-0 font-mono text-xs break-all text-soft select-text';
const NOTE = 'text-xs leading-[17px] text-muted';

/** The name of the setting a control sits in, so the control can be announced with it. */
const RowName = createContext('');

function Choice<T extends string | number | boolean>({ value, options, label, onPick, disabled = false }: { value: T; options: readonly T[]; label: (option: T) => string; onPick: (option: T) => void; disabled?: boolean }) {
  const name = useContext(RowName);
  return <Segmented label={name} wrap items={options.map((option) => ({ value: option, label: label(option) }))} value={value} onChange={onPick} disabled={disabled} />;
}

const Toggle = Switch;

/** One setting: its name, the control, and a line that says what it does. `stacked` puts a wide control below the name. */
function Row({ label, hint, stacked = false, children }: { label: string; hint?: ReactNode; stacked?: boolean; children: ReactNode }) {
  return (
    <RowName.Provider value={label}>
      <div className={cx('grid items-start gap-x-5 gap-y-1.5 border-b border-line py-3.5 first:pt-1 last:border-b-0 max-[640px]:grid-cols-1', stacked ? 'grid-cols-1' : 'grid-cols-[148px_minmax(0,1fr)]')}>
        <span className="pt-1 text-sm font-medium text-fg max-[640px]:pt-0">{label}</span>
        <div className="grid min-w-0 justify-items-start gap-2">
          {children}
          {hint && <p className={NOTE}>{hint}</p>}
        </div>
      </div>
    </RowName.Provider>
  );
}

/** A dollar amount that is checked when the field is left, so half-typed numbers are not rewritten. */
function MoneyField({ value, label, onCommit }: { value: number; label: string; onCommit: (value: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const next = money(text, value);
    setText(String(next));
    if (next !== value) onCommit(next);
  };
  return (
    <label className="flex items-center gap-1.5">
      <span className="num text-muted">$</span>
      <input
        className={cx(fieldInput, 'num w-[11ch]')}
        inputMode="decimal"
        aria-label={label}
        value={text}
        spellCheck={false}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit();
        }}
      />
    </label>
  );
}

export function SettingsDialog({ link, providers, settings, overview, budget, pausedUntil, onChange, onToast, onClose, start = 'general' }: Props) {
  const [section, setSection] = useState<SectionId>(start);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [prices, setPrices] = useState<PriceRow[] | null>(null);
  const [unpriced, setUnpriced] = useState<string[]>([]);
  const [progress, setProgress] = useState<UsageProgress | null>(null);
  const [update, setUpdate] = useState<UpdateCheck | 'checking' | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const [busyAgent, setBusyAgent] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const reload = useCallback(async () => {
    if (!link) return;
    try {
      setInfo(await link.info());
      setFailure(null);
    } catch (reason) {
      setFailure(String(reason));
    }
  }, [link]);

  useEffect(() => void reload(), [reload]);

  // The index size and the files it holds change while it reads, so the Data section keeps asking.
  useEffect(() => {
    if (!link || section !== 'data') return;
    let alive = true;
    const load = () => link.usage.progress().then((next) => alive && setProgress(next), () => {});
    void load();
    void link.prices().then((rows) => alive && setPrices(rows), () => {});
    const timer = setInterval(load, 1500);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [link, section]);

  // Asked again after every price change, so a model that just got a price leaves the list.
  useEffect(() => {
    if (!link || section !== 'data' || !prices) return;
    let alive = true;
    void link.unpricedModels().then((models) => alive && setUnpriced(models), () => {});
    return () => {
      alive = false;
    };
  }, [link, section, prices]);

  /** Changes the price list in Rust and shows the list it answers with; false when it was refused. */
  const editPrices = async (job: () => Promise<PriceRow[]>) => {
    try {
      setPrices(await job());
      return true;
    } catch (reason) {
      onToast({ ok: false, message: String(reason) });
      return false;
    }
  };

  /** Runs something Rust does, reports a failure, and reads the app's state again. */
  const act = async (job: () => Promise<unknown>, done?: string) => {
    try {
      await job();
      if (done) onToast({ ok: true, message: done });
    } catch (reason) {
      onToast({ ok: false, message: String(reason) });
    }
    await reload();
  };

  const resetAll = () => {
    setConfirmReset(false);
    resetSettings();
    void act(async () => {
      if (!link) return;
      await link.setPrefs({ startMinimized: false, closeToTray: false, alwaysOnTop: false });
      if (info?.autostart) await link.setAutostart(false);
      if (info?.prefs.configDir) await link.resetConfigDir();
      for (const id of info?.prefs.disabledAgents ?? []) await link.setAgentEnabled(id, true);
      setPrices(await link.resetPrices());
    }, 'Settings are back to their defaults.');
  };

  /** Rust answers with the new preferences; until the next snapshot they are what the toggles show. */
  const setAgent = async (id: string, enabled: boolean) => {
    if (!link) return;
    setBusyAgent(id);
    try {
      const prefs = await link.setAgentEnabled(id, enabled);
      setInfo((before) => (before ? { ...before, prefs } : before));
    } catch (reason) {
      onToast({ ok: false, message: String(reason) });
    } finally {
      setBusyAgent(null);
    }
  };
  const agentEnabled = (provider: ProviderInfo) => (info ? !info.prefs.disabledAgents.includes(provider.id) : provider.enabled);

  const paused = pausedUntil > Date.now();
  const lines = budget?.lines ?? [];
  /** Agents with a budget, and the others this computer has, for the per-tool budgets. */
  const budgetAgents = [...new Set([...Object.keys(settings.agentBudgets), ...(providers ?? []).filter((provider) => provider.found && agentEnabled(provider)).map((provider) => provider.id)])];
  const setAgentBudget = (agent: string, patch: Partial<{ daily: number; monthly: number }>) => {
    const before = settings.agentBudgets[agent] ?? { daily: 0, monthly: 0 };
    onChange({ agentBudgets: { ...settings.agentBudgets, [agent]: { ...before, ...patch } } });
  };
  const noTray = info ? !info.tray : false;
  const noApp = !link || !info;

  return (
    <Dialog title="Settings" large onClose={onClose}>
      <div className="grid h-[min(580px,calc(100vh-190px))] min-h-0 grid-cols-[148px_minmax(0,1fr)] gap-x-6 gap-y-2 max-[640px]:grid-cols-1 max-[640px]:grid-rows-[auto_minmax(0,1fr)]">
        <nav className="flex min-w-0 flex-col gap-0.5 max-[640px]:flex-row max-[640px]:flex-wrap" aria-label="Settings sections">
          {SECTIONS.map(([id, label]) => (
            <button
              key={id}
              type="button"
              className={cx(
                'flex h-7 cursor-pointer items-center truncate rounded-sm px-2.5 text-left text-sm transition-colors duration-150',
                section === id ? 'bg-phosphor/12 font-medium text-phosphor' : 'text-soft hover:bg-fg/6 hover:text-fg',
              )}
              aria-current={section === id ? 'page' : undefined}
              onClick={() => setSection(id)}
            >
              {label}
            </button>
          ))}
        </nav>
        <div className="min-h-0 min-w-0 overflow-x-hidden overflow-y-auto pr-2 [scrollbar-width:thin]">
          {failure && <p className="mb-2 text-xs text-red select-text">Could not read the app's state: {failure}</p>}

          {section === 'general' && (
            <>
              <Row label="Refresh" hint="How often sessions, tokens and system stats are read.">
                <Choice value={settings.intervalMs} options={INTERVALS} label={(ms) => `${ms / 1000}s`} onPick={(intervalMs) => onChange({ intervalMs })} />
              </Row>
              <Row label="Launch at login" hint="Starts the app when you sign in to this computer.">
                <Toggle on={info?.autostart ?? false} label="Launch at login" disabled={noApp} onChange={(enabled) => void act(() => link!.setAutostart(enabled))} />
              </Row>
              <Row label="Start in tray" hint={noTray ? 'This desktop has no tray, so the window always opens.' : 'Opens without a window; the tray icon brings it back.'}>
                <Toggle on={info?.prefs.startMinimized ?? false} label="Start minimized to the tray" disabled={noApp || noTray} onChange={(startMinimized) => void act(() => link!.setPrefs({ startMinimized }))} />
              </Row>
              <Row label="Close button" hint="Hidden in the tray, the app keeps watching sessions and sending notifications.">
                <Choice value={info?.prefs.closeToTray ?? false} options={[false, true]} disabled={noApp || noTray} label={(toTray) => (toTray ? 'Hide to tray' : 'Quit')} onPick={(closeToTray) => void act(() => link!.setPrefs({ closeToTray }))} />
              </Row>
              <Row label="Always on top" hint="Keeps the window above other windows.">
                <Toggle on={info?.prefs.alwaysOnTop ?? false} label="Always on top" disabled={noApp} onChange={(alwaysOnTop) => void act(() => link!.setPrefs({ alwaysOnTop }))} />
              </Row>
              <Row label="System stats" hint="Sampling reads CPU, memory, disks, network and the agents' processes on every refresh. Off, the System tab and the strip stay empty.">
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
                  <span className="flex items-center gap-2"><Toggle on={settings.systemSampling} label="Sample system stats" onChange={(systemSampling) => onChange({ systemSampling })} /><span className="text-xs text-soft">Sampling</span></span>
                  <span className="flex items-center gap-2"><Toggle on={settings.systemStrip} label="Show the system strip on the Sessions tab" disabled={!settings.systemSampling} onChange={(systemStrip) => onChange({ systemStrip })} /><span className="text-xs text-soft">Strip on Sessions</span></span>
                </div>
              </Row>
            </>
          )}

          {section === 'appearance' && (
            <>
              <Row label="Style" hint="Corners, type and surfaces. Mode, theme and accent set the colours and work with every style.">
                <StylePicker value={settings.style} onPick={(style) => onChange({ style })} />
              </Row>
              <Row label="Mode">
                <Choice value={settings.appearance} options={APPEARANCES} label={(mode) => sentence(mode)} onPick={(appearance) => onChange({ appearance })} />
              </Row>
              <Row label="Theme">
                <Choice value={settings.theme} options={THEMES} label={(theme) => sentence(theme)} onPick={(theme) => onChange({ theme })} />
              </Row>
              <Row label="Accent" hint="The colour of selection and live marks. Amber, green and red stay reserved for needs-input, working and errors.">
                <Choice value={settings.accent} options={ACCENTS} label={(accent) => sentence(accent)} onPick={(accent) => onChange({ accent })} />
              </Row>
              <Row label="Scanlines" hint="Faint horizontal lines over the window, as on a CRT. Off by default.">
                <Toggle on={settings.scanlines} label="Scanlines" onChange={(scanlines) => onChange({ scanlines })} />
              </Row>
              <Row label="Density" hint="Compact tightens the spacing so more rows fit.">
                <Choice value={settings.density} options={DENSITIES} label={(density) => sentence(density)} onPick={(density) => onChange({ density })} />
              </Row>
              <Row label="Text size" hint="Scales the whole window.">
                <Choice value={settings.fontScale} options={FONT_SCALES} label={(scale) => `${Math.round(scale * 100)}%`} onPick={(fontScale) => onChange({ fontScale })} />
              </Row>
              <Row label="Reduce motion" hint="Stops blinking lamps and transitions. The system's reduced-motion setting does the same.">
                <Toggle on={settings.reduceMotion} label="Reduce motion" onChange={(reduceMotion) => onChange({ reduceMotion })} />
              </Row>
            </>
          )}

          {section === 'notifications' && (
            <>
              <Row label="Needs input" hint="A session starts waiting for your input or approval.">
                <Toggle on={settings.notifyWaiting} label="Notify when a session needs input" onChange={(notifyWaiting) => onChange({ notifyWaiting })} />
              </Row>
              <Row label="Quiet while working" hint="A working session wrote nothing for this long. It may be waiting for you, or a command may be stuck. A CLI that records when it waits, such as Claude Code, gets at least 10 minutes. The list uses the same time.">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.notifyQuiet} label="Notify when a working session goes quiet" onChange={(notifyQuiet) => onChange({ notifyQuiet })} />
                  <Choice value={settings.quietMinutes} options={QUIET_MINUTES} label={(minutes) => `${minutes}m`} onPick={(quietMinutes) => onChange({ quietMinutes })} />
                </div>
              </Row>
              <Row label="Finished" hint="A session goes idle after working at least this long.">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.notifyFinished} label="Notify when a session finished" onChange={(notifyFinished) => onChange({ notifyFinished })} />
                  <Choice value={settings.minBusySec} options={MIN_BUSY_SECONDS} disabled={!settings.notifyFinished} label={(seconds) => (seconds < 60 ? `${seconds}s` : `${seconds / 60}m`)} onPick={(minBusySec) => onChange({ minBusySec })} />
                </div>
              </Row>
              <Row label="Error streak" hint="This many tool results in a row came back as errors.">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.notifyErrors} label="Notify on an error streak" onChange={(notifyErrors) => onChange({ notifyErrors })} />
                  <Choice value={settings.errorStreak} options={ERROR_STREAKS} disabled={!settings.notifyErrors} label={(count) => `${count} in a row`} onPick={(errorStreak) => onChange({ errorStreak })} />
                </div>
              </Row>
              <Row label="Session cost" hint="A running session's estimated cost passes this amount (API prices).">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.notifyCost} label="Notify on session cost" onChange={(notifyCost) => onChange({ notifyCost })} />
                  <MoneyField value={settings.costThreshold} label="Session cost threshold in dollars" onCommit={(costThreshold) => onChange({ costThreshold })} />
                </div>
              </Row>
              <Row label="Budget" hint="Today's or this month's estimated cost reaches the warning level or the budget. Set the amounts under Budget.">
                <Toggle on={settings.notifyBudget} label="Notify on budget levels" onChange={(notifyBudget) => onChange({ notifyBudget })} />
              </Row>
              <Row label="Plan limit" hint="A limit a CLI reports reaches the warning level set under Budget or is used up. Only Codex CLI reports one.">
                <Toggle on={settings.notifyLimit} label="Notify on plan limits" onChange={(notifyLimit) => onChange({ notifyLimit })} />
              </Row>
              <Row label="Quiet hours" hint="No notifications between these local times, also past midnight. The dashboard still shows everything.">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.quietHours} label="Quiet hours" onChange={(quietHours) => onChange({ quietHours })} />
                  <input type="time" className={cx(fieldInput, 'num')} aria-label="Quiet hours start" disabled={!settings.quietHours} value={settings.quietFrom} onChange={(event) => TIME.test(event.target.value) && onChange({ quietFrom: event.target.value })} />
                  <span className="text-xs text-muted">to</span>
                  <input type="time" className={cx(fieldInput, 'num')} aria-label="Quiet hours end" disabled={!settings.quietHours} value={settings.quietTo} onChange={(event) => TIME.test(event.target.value) && onChange({ quietTo: event.target.value })} />
                </div>
              </Row>
              <Row label="Chime" hint="A short tone from the app with each notification. The notification's own sound is set in the operating system.">
                <div className="flex flex-wrap items-center gap-2.5">
                  <Toggle on={settings.chime} label="Chime" onChange={(chime) => onChange({ chime })} />
                  <button type="button" className={button('secondary', 'sm')} onClick={playChime}>Test</button>
                </div>
              </Row>
              <Row label="Pause" hint={paused ? `Paused until ${hourMinute(pausedUntil)}. Also in the tray menu.` : 'Holds every notification back for an hour. Also in the tray menu.'}>
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button(paused ? 'warn' : 'secondary')} disabled={!link} onClick={() => void act(() => link!.pauseNotifications(paused ? 0 : 60))}>
                    {paused ? 'Resume now' : 'Pause 1 hour'}
                  </button>
                </div>
              </Row>
            </>
          )}

          {section === 'budget' && (
            <>
              <Row label="Daily" hint="0 means no daily budget.">
                <MoneyField value={settings.budgetDaily} label="Daily budget in dollars" onCommit={(budgetDaily) => onChange({ budgetDaily })} />
              </Row>
              <Row label="Monthly" hint="For the calendar month. 0 means no monthly budget.">
                <MoneyField value={settings.budgetMonthly} label="Monthly budget in dollars" onCommit={(budgetMonthly) => onChange({ budgetMonthly })} />
              </Row>
              <Row label="Per CLI" hint="Budgets for one agent CLI, next to the ones above. 0 means none.">
                {budgetAgents.length === 0 ? (
                  <span className="text-xs text-muted">{providers ? 'No agent CLI was found on this computer.' : 'Waiting for the first snapshot.'}</span>
                ) : (
                  <div className="grid w-full max-w-[460px] grid-cols-[18px_minmax(0,1fr)_auto_auto] items-center gap-x-3 gap-y-1.5">
                    <span />
                    <span />
                    <span className={dataHead}>Daily</span>
                    <span className={dataHead}>Monthly</span>
                    {budgetAgents.map((agent) => {
                      const set = settings.agentBudgets[agent] ?? { daily: 0, monthly: 0 };
                      const spend = overview?.agents.find((item) => item.agent === agent);
                      return (
                        <div key={agent} className="contents">
                          <AgentGlyph agent={agent} size={16} />
                          <span className="min-w-0 truncate text-sm" title={spend ? `Today est. ${usd(spend.today.cost, spend.today.costPartial)} · this month est. ${usd(spend.calendarMonth.cost, spend.calendarMonth.costPartial)}` : 'No usage this month'}>{agentLabel(agent)}</span>
                          <MoneyField value={set.daily} label={`Daily budget for ${agentLabel(agent)} in dollars`} onCommit={(daily) => setAgentBudget(agent, { daily })} />
                          <MoneyField value={set.monthly} label={`Monthly budget for ${agentLabel(agent)} in dollars`} onCommit={(monthly) => setAgentBudget(agent, { monthly })} />
                        </div>
                      );
                    })}
                  </div>
                )}
              </Row>
              <Row label="Warn at" hint="From this share of a budget Today on the Sessions tab turns amber; at the budget it turns red.">
                <Choice value={settings.budgetWarnPercent} options={BUDGET_WARN_PERCENTS} label={(percent) => `${percent}%`} onPick={(budgetWarnPercent) => onChange({ budgetWarnPercent })} />
              </Row>
              <Row label="Now">
                {overview ? (
                  <div className="grid gap-1 text-xs tabular-nums select-text">
                    {lines.length === 0 && <span className="text-muted">No budget is set. Today est. {usd(overview.today.cost, overview.today.costPartial)} · this month est. {usd(overview.calendarMonth.cost, overview.calendarMonth.costPartial)}</span>}
                    {lines.map((line) => (
                      <span key={`${line.agent ?? ''}:${line.period}`} className={line.level === 'crit' ? 'text-red' : line.level === 'warn' ? 'text-amber' : undefined}>{line.text}</span>
                    ))}
                  </div>
                ) : (
                  <span className="text-xs text-muted">The usage index has not answered yet.</span>
                )}
                <p className={NOTE}>Costs are estimates at API prices; subscription plans are billed differently.</p>
              </Row>
            </>
          )}

          {section === 'data' && (
            <>
              <Row label="Claude folder" hint="Claude Code's folder. Default: $CLAUDE_CONFIG_DIR, else ~/.claude. A chosen folder must contain projects or sessions. It is only read. Other agent CLIs are listed under Agents.">
                <span className={PATH}>{info?.configDir ?? '—'}</span>
                {info?.configDirError && <p className="text-xs text-red select-text">The chosen folder is not used: {info.configDirError}</p>}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('secondary')} disabled={!link} onClick={() => void act(async () => {
                    const picked = await link!.chooseConfigDir();
                    if (picked) onToast({ ok: true, message: `Reading ${picked}` });
                  })}>
                    Choose folder…
                  </button>
                  <button type="button" className={button('ghost')} disabled={!link || !info?.prefs.configDir} onClick={() => void act(() => link!.resetConfigDir(), 'Reading the default Claude Code folder.')}>Use default</button>
                </div>
              </Row>
              <Row label="Usage index" hint="A cache in the app's own data folder, never inside an agent CLI's folder. Rebuilding reads every transcript again.">
                <span className={PATH}>{info?.usageCache ?? '—'}</span>
                <span className="text-xs text-muted tabular-nums">
                  {bytesLabel(progress?.cacheBytes ?? info?.usageCacheBytes ?? 0)} · {progress ? `${progress.indexedFiles} transcripts` : '…'}
                  {progress?.running ? ` · ${progressLabel(progress)}` : ''}
                </span>
                {progress?.error && <p className="text-xs text-red select-text">{progress.error}</p>}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('secondary')} disabled={!link || progress?.running} onClick={() => void act(() => link!.rebuildUsage(), 'Rebuilding the usage index in the background.')}>Rebuild index</button>
                </div>
              </Row>
              <Row label="Trash" hint="Deleted skills and agents are moved here, next to where they were. Nothing is deleted for good.">
                {info && info.trashDirs.length === 0 && <span className="text-xs text-muted">Nothing has been deleted yet.</span>}
                {info?.trashDirs.map((dir) => <span key={dir} className={PATH}>{dir}</span>)}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('secondary')} disabled={!link || !info?.trashDirs.length} onClick={() => void act(() => link!.openTrash())}>Open trash folder</button>
                </div>
              </Row>
              <Row label="Prices" stacked hint="US dollars per million tokens, as used for every estimate. The app ships with the vendors' API list prices; a price you change applies to past usage too. “—” means the vendor does not bill cache writes.">
                {prices ? (
                  <PriceTable rows={prices} unpriced={unpriced} onSet={(model, price) => editPrices(() => link!.setPrice(model, price))} onReset={() => editPrices(() => link!.resetPrices())} />
                ) : (
                  link ? <SkeletonRows rows={5} label="Reading the price list" className="w-full" /> : <span className="text-xs text-muted">Shown in the desktop app.</span>
                )}
              </Row>
            </>
          )}

          {section === 'agents' && (
            <>
              <p className={cx(NOTE, 'pb-2')}>A tool that is off is not read at all: no sessions, usage or skills. Claude Code&apos;s folder is chosen under Data.</p>
              {!providers && (link ? <SkeletonRows rows={6} label="Waiting for the first snapshot" /> : <p className="text-xs text-muted">Shown in the desktop app.</p>)}
              {providers?.map((provider) => {
                const enabled = agentEnabled(provider);
                return (
                  <div key={provider.id} className="grid grid-cols-[18px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-0.5 border-b border-line py-2.5 last:border-b-0">
                    <AgentGlyph agent={provider.id} size={18} />
                    <div className="grid min-w-0 gap-0.5">
                      <span className="flex min-w-0 items-center gap-2">
                        <span className={cx('truncate text-sm font-medium', !provider.found && 'text-soft')}>{agentLabel(provider.id)}</span>
                        <span className={cx('shrink-0 rounded-sm px-1.5 text-2xs font-medium', provider.found ? 'bg-ok/12 text-ok' : 'bg-fg/6 text-muted')}>{provider.found ? 'Found' : 'Not found'}</span>
                        {enabled && provider.found && <span className="shrink-0 text-2xs text-muted tabular-nums">{provider.sessions} running</span>}
                      </span>
                      {provider.dataDir ? <MiddleEllipsis text={provider.dataDir} className="text-2xs text-muted select-text" /> : <span className="text-2xs text-muted">No data folder known</span>}
                    </div>
                    <Toggle
                      on={enabled}
                      label={`Read ${agentLabel(provider.id)}`}
                      disabled={!link || busyAgent !== null}
                      onChange={(next) => void setAgent(provider.id, next)}
                    />
                  </div>
                );
              })}
            </>
          )}

          {section === 'about' && (
            <>
              <Row label="Version">
                <span className="text-sm font-medium text-fg">{info ? <>{info.name} <span className="num font-normal text-soft">v{info.version}</span></> : 'AGENT-DASH'}</span>
                <p className={NOTE}>A desktop dashboard for local coding-agent sessions. It only reads the agent CLIs&apos; folders; the one thing it moves is a Claude Code skill or agent you delete, into a trash folder.</p>
              </Row>
              <Row label="Updates" hint="Asks GitHub for the latest release when you press the button. Nothing is downloaded or installed.">
                <div className="flex flex-wrap items-center gap-1.5">
                  <button type="button" className={button('secondary')} disabled={!info || update === 'checking'} onClick={() => {
                    if (!info) return;
                    setUpdate('checking');
                    void checkForUpdate(info.version).then(setUpdate);
                  }}>
                    {update === 'checking' ? 'Checking…' : 'Check for updates'}
                  </button>
                  {update && update !== 'checking' && update.state === 'available' && <button type="button" className={button('primary')} onClick={() => void act(() => link!.openLink('releases'))}>Open releases</button>}
                </div>
                {update && update !== 'checking' && <p className={cx('text-xs select-text', update.state === 'error' ? 'text-red' : update.state === 'available' ? 'text-phosphor' : 'text-muted')} role="status">{update.message}</p>}
              </Row>
              <Row label="Links" hint="Opens in your browser.">
                <div className="flex flex-wrap gap-1.5">
                  {LINKS.map(([id, label]) => (
                    <button key={id} type="button" className={button('secondary')} disabled={!link} onClick={() => void act(() => link!.openLink(id))}>{label}</button>
                  ))}
                </div>
              </Row>
              <Row label="App data" hint="Preferences, the window's place and the usage index.">
                <span className={PATH}>{info?.dataDir ?? '—'}</span>
              </Row>
            </>
          )}
        </div>
      </div>
      <div className="mt-1 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-4">
        <div className="flex flex-wrap items-center gap-1.5">
          {confirmReset ? (
            <>
              <button type="button" className={button('danger')} onClick={resetAll}>Reset everything</button>
              <button type="button" className={button('ghost')} onClick={() => setConfirmReset(false)}>Keep</button>
              <span className={NOTE}>All sections, launch at login, the chosen folder, the agents that are off and your prices go back to their defaults.</span>
            </>
          ) : (
            <button type="button" className={button('ghost')} onClick={() => setConfirmReset(true)}>Reset to defaults</button>
          )}
        </div>
        <button type="button" className={button('primary')} onClick={onClose}>Done</button>
      </div>
    </Dialog>
  );
}
