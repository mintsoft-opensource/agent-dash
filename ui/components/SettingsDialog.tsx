'use client';

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { budgetLines, budgetText } from '@/lib/budget';
import { agentLabel } from '@/lib/agents';
import { NO_CACHE_WRITE, priceCell, priceModel, usd } from '@/lib/format';
import { playChime, type AgentLink } from '@/lib/link';
import { ACCENTS, APPEARANCES, BUDGET_WARN_PERCENTS, DENSITIES, ERROR_STREAKS, FONT_SCALES, INTERVALS, MIN_BUSY_SECONDS, THEMES, money, resetSettings, type Settings } from '@/lib/settings';
import type { AppInfo, AppLinkId, PriceRow, ProviderInfo } from '@/lib/types';
import { checkForUpdate, type UpdateCheck } from '@/lib/update';
import { bytesLabel, hourMinute, localDay, progressLabel, type UsageOverview, type UsageProgress } from '@/lib/usage';
import { AgentGlyph } from './icons';
import { MiddleEllipsis } from './MiddleEllipsis';
import type { ToastInput } from './Toasts';
import { Dialog, button, caption, cx, fieldInput } from './ui';

interface Props {
  link: AgentLink | null;
  /** Every agent CLI the app knows, from the latest snapshot; null before the first one. */
  providers: ProviderInfo[] | null;
  settings: Settings;
  /** Today's and this month's estimated cost, for the budget section. */
  overview: UsageOverview | null;
  pausedUntil: number;
  onChange: (patch: Partial<Settings>) => void;
  onToast: (toast: ToastInput) => void;
  onClose: () => void;
  /** The section to open on; GENERAL when left out. */
  start?: SettingsSection;
}

const SECTIONS = [
  ['general', 'GENERAL'],
  ['appearance', 'APPEARANCE'],
  ['notifications', 'NOTIFICATIONS'],
  ['budget', 'BUDGET'],
  ['data', 'DATA'],
  ['agents', 'AGENTS'],
  ['about', 'ABOUT'],
] as const;
type SectionId = (typeof SECTIONS)[number][0];
export type SettingsSection = SectionId;

const LINKS: [AppLinkId, string][] = [
  ['repository', 'REPOSITORY'],
  ['releases', 'RELEASES'],
  ['issues', 'ISSUES'],
];
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
const PATH = 'min-w-0 text-[11px] break-all select-text';
const NOTE = 'text-[10.5px] leading-snug text-muted';

function Choice<T extends string | number | boolean>({ value, options, label, onPick, disabled = false }: { value: T; options: readonly T[]; label: (option: T) => string; onPick: (option: T) => void; disabled?: boolean }) {
  return (
    <div className="flex flex-wrap gap-1.5" role="radiogroup">
      {options.map((option) => (
        <button key={String(option)} type="button" role="radio" aria-checked={option === value} disabled={disabled} className={button(option === value ? 'on' : 'plain')} onClick={() => onPick(option)}>
          {label(option)}
        </button>
      ))}
    </div>
  );
}

function Toggle({ on, label, disabled = false, onChange }: { on: boolean; label: string; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} disabled={disabled} className={cx(button(on ? 'on' : 'plain'), 'min-w-[5.5ch]')} onClick={() => onChange(!on)}>
      {on ? 'ON' : 'OFF'}
    </button>
  );
}

/** One setting: its name, the control, and a line that says what it does. */
function Row({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[132px_minmax(0,1fr)] items-start gap-x-4 gap-y-1 border-b border-line py-2.5 last:border-b-0 max-[640px]:grid-cols-1">
      <span className={cx(caption, 'pt-[7px] max-[640px]:pt-0')}>{label}</span>
      <div className="grid min-w-0 justify-items-start gap-1.5">
        {children}
        {hint && <p className={NOTE}>{hint}</p>}
      </div>
    </div>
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
      <span className="text-muted">$</span>
      <input
        className={cx(fieldInput, 'w-[11ch] tabular-nums')}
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

export function SettingsDialog({ link, providers, settings, overview, pausedUntil, onChange, onToast, onClose, start = 'general' }: Props) {
  const [section, setSection] = useState<SectionId>(start);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [prices, setPrices] = useState<PriceRow[] | null>(null);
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
  const lines = budgetLines(overview, settings, localDay(new Date()));
  const noTray = info ? !info.tray : false;
  const noApp = !link || !info;

  return (
    <Dialog title="SETTINGS" large onClose={onClose}>
      <div className="grid h-[min(560px,calc(100vh-190px))] min-h-0 grid-cols-[132px_minmax(0,1fr)] gap-x-5 gap-y-2 max-[640px]:grid-cols-1 max-[640px]:grid-rows-[auto_minmax(0,1fr)]">
        <nav className="flex min-w-0 flex-col gap-1 max-[640px]:flex-row max-[640px]:flex-wrap" aria-label="Settings sections">
          {SECTIONS.map(([id, label]) => (
            <button key={id} type="button" className={cx(button(section === id ? 'on' : 'quiet'), 'truncate text-left max-[640px]:px-2')} aria-current={section === id ? 'page' : undefined} onClick={() => setSection(id)}>
              {label}
            </button>
          ))}
        </nav>
        <div className="min-h-0 min-w-0 overflow-x-hidden overflow-y-auto pr-1 [scrollbar-width:thin]">
          {failure && <p className="mb-2 text-[11px] text-red select-text">Could not read the app's state: {failure}</p>}

          {section === 'general' && (
            <>
              <Row label="REFRESH" hint="How often sessions, tokens and system stats are read.">
                <Choice value={settings.intervalMs} options={INTERVALS} label={(ms) => `${ms / 1000}s`} onPick={(intervalMs) => onChange({ intervalMs })} />
              </Row>
              <Row label="LAUNCH AT LOGIN" hint="Starts the app when you sign in to this computer.">
                <Toggle on={info?.autostart ?? false} label="Launch at login" disabled={noApp} onChange={(enabled) => void act(() => link!.setAutostart(enabled))} />
              </Row>
              <Row label="START IN TRAY" hint={noTray ? 'This desktop has no tray, so the window always opens.' : 'Opens without a window; the tray icon brings it back.'}>
                <Toggle on={info?.prefs.startMinimized ?? false} label="Start minimized to the tray" disabled={noApp || noTray} onChange={(startMinimized) => void act(() => link!.setPrefs({ startMinimized }))} />
              </Row>
              <Row label="CLOSE BUTTON" hint="Hidden in the tray, the app keeps watching sessions and sending notifications.">
                <Choice value={info?.prefs.closeToTray ?? false} options={[false, true]} disabled={noApp || noTray} label={(toTray) => (toTray ? 'HIDE TO TRAY' : 'QUIT')} onPick={(closeToTray) => void act(() => link!.setPrefs({ closeToTray }))} />
              </Row>
              <Row label="ALWAYS ON TOP" hint="Keeps the window above other windows.">
                <Toggle on={info?.prefs.alwaysOnTop ?? false} label="Always on top" disabled={noApp} onChange={(alwaysOnTop) => void act(() => link!.setPrefs({ alwaysOnTop }))} />
              </Row>
              <Row label="SYSTEM STATS" hint="Sampling reads CPU, memory, disks, network and the agents' processes on every refresh. Off, the SYSTEM tab and the strip stay empty.">
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
                  <span className="flex items-center gap-2"><Toggle on={settings.systemSampling} label="Sample system stats" onChange={(systemSampling) => onChange({ systemSampling })} /><span className="text-[11px] text-muted">sampling</span></span>
                  <span className="flex items-center gap-2"><Toggle on={settings.systemStrip} label="Show the system strip on the Sessions tab" disabled={!settings.systemSampling} onChange={(systemStrip) => onChange({ systemStrip })} /><span className="text-[11px] text-muted">strip on SESSIONS</span></span>
                </div>
              </Row>
              <Row label="LANGUAGE" hint="English is the only language for now.">
                <Choice value={settings.language} options={['en'] as const} label={() => 'ENGLISH'} onPick={(language) => onChange({ language })} />
              </Row>
            </>
          )}

          {section === 'appearance' && (
            <>
              <Row label="MODE">
                <Choice value={settings.appearance} options={APPEARANCES} label={(mode) => mode.toUpperCase()} onPick={(appearance) => onChange({ appearance })} />
              </Row>
              <Row label="THEME">
                <Choice value={settings.theme} options={THEMES} label={(theme) => theme.toUpperCase()} onPick={(theme) => onChange({ theme })} />
              </Row>
              <Row label="ACCENT" hint="The colour of selection and live marks. Amber, green and red stay reserved for needs-input, working and errors.">
                <Choice value={settings.accent} options={ACCENTS} label={(accent) => accent.toUpperCase()} onPick={(accent) => onChange({ accent })} />
              </Row>
              <Row label="SCANLINES">
                <Toggle on={settings.scanlines} label="Scanlines" onChange={(scanlines) => onChange({ scanlines })} />
              </Row>
              <Row label="DENSITY" hint="Compact tightens the spacing so more rows fit.">
                <Choice value={settings.density} options={DENSITIES} label={(density) => density.toUpperCase()} onPick={(density) => onChange({ density })} />
              </Row>
              <Row label="TEXT SIZE" hint="Scales the whole window.">
                <Choice value={settings.fontScale} options={FONT_SCALES} label={(scale) => `${Math.round(scale * 100)}%`} onPick={(fontScale) => onChange({ fontScale })} />
              </Row>
              <Row label="REDUCE MOTION" hint="Stops blinking lamps and transitions. The system's reduced-motion setting does the same.">
                <Toggle on={settings.reduceMotion} label="Reduce motion" onChange={(reduceMotion) => onChange({ reduceMotion })} />
              </Row>
            </>
          )}

          {section === 'notifications' && (
            <>
              <Row label="NEEDS INPUT" hint="A session starts waiting for your input or approval.">
                <Toggle on={settings.notifyWaiting} label="Notify when a session needs input" onChange={(notifyWaiting) => onChange({ notifyWaiting })} />
              </Row>
              <Row label="FINISHED" hint="A session goes idle after working at least this long.">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Toggle on={settings.notifyFinished} label="Notify when a session finished" onChange={(notifyFinished) => onChange({ notifyFinished })} />
                  <Choice value={settings.minBusySec} options={MIN_BUSY_SECONDS} disabled={!settings.notifyFinished} label={(seconds) => (seconds < 60 ? `${seconds}s` : `${seconds / 60}m`)} onPick={(minBusySec) => onChange({ minBusySec })} />
                </div>
              </Row>
              <Row label="ERROR STREAK" hint="This many tool results in a row came back as errors.">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Toggle on={settings.notifyErrors} label="Notify on an error streak" onChange={(notifyErrors) => onChange({ notifyErrors })} />
                  <Choice value={settings.errorStreak} options={ERROR_STREAKS} disabled={!settings.notifyErrors} label={(count) => `${count} IN A ROW`} onPick={(errorStreak) => onChange({ errorStreak })} />
                </div>
              </Row>
              <Row label="SESSION COST" hint="A running session's estimated cost passes this amount (API list prices).">
                <div className="flex flex-wrap items-center gap-2">
                  <Toggle on={settings.notifyCost} label="Notify on session cost" onChange={(notifyCost) => onChange({ notifyCost })} />
                  <MoneyField value={settings.costThreshold} label="Session cost threshold in dollars" onCommit={(costThreshold) => onChange({ costThreshold })} />
                </div>
              </Row>
              <Row label="BUDGET" hint="Today's or this month's estimated cost reaches the warning level or the budget. Set the amounts under BUDGET.">
                <Toggle on={settings.notifyBudget} label="Notify on budget levels" onChange={(notifyBudget) => onChange({ notifyBudget })} />
              </Row>
              <Row label="QUIET HOURS" hint="No notifications between these local times, also past midnight. The dashboard still shows everything.">
                <div className="flex flex-wrap items-center gap-2">
                  <Toggle on={settings.quietHours} label="Quiet hours" onChange={(quietHours) => onChange({ quietHours })} />
                  <input type="time" className={cx(fieldInput, 'tabular-nums')} aria-label="Quiet hours start" disabled={!settings.quietHours} value={settings.quietFrom} onChange={(event) => TIME.test(event.target.value) && onChange({ quietFrom: event.target.value })} />
                  <span className="text-muted">to</span>
                  <input type="time" className={cx(fieldInput, 'tabular-nums')} aria-label="Quiet hours end" disabled={!settings.quietHours} value={settings.quietTo} onChange={(event) => TIME.test(event.target.value) && onChange({ quietTo: event.target.value })} />
                </div>
              </Row>
              <Row label="CHIME" hint="A short tone from the app with each notification. The notification's own sound is set in the operating system.">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Toggle on={settings.chime} label="Chime" onChange={(chime) => onChange({ chime })} />
                  <button type="button" className={button('quiet')} onClick={playChime}>TEST</button>
                </div>
              </Row>
              <Row label="PAUSE" hint={paused ? `Paused until ${hourMinute(pausedUntil)}. Also in the tray menu.` : 'Holds every notification back for an hour. Also in the tray menu.'}>
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button(paused ? 'warn' : 'plain')} disabled={!link} onClick={() => void act(() => link!.pauseNotifications(paused ? 0 : 60))}>
                    {paused ? 'RESUME NOW' : 'PAUSE 1 HOUR'}
                  </button>
                </div>
              </Row>
            </>
          )}

          {section === 'budget' && (
            <>
              <Row label="DAILY" hint="0 means no daily budget.">
                <MoneyField value={settings.budgetDaily} label="Daily budget in dollars" onCommit={(budgetDaily) => onChange({ budgetDaily })} />
              </Row>
              <Row label="MONTHLY" hint="For the calendar month. 0 means no monthly budget.">
                <MoneyField value={settings.budgetMonthly} label="Monthly budget in dollars" onCommit={(budgetMonthly) => onChange({ budgetMonthly })} />
              </Row>
              <Row label="WARN AT" hint="From this share of a budget TODAY on the Sessions tab turns amber; at the budget it turns red.">
                <Choice value={settings.budgetWarnPercent} options={BUDGET_WARN_PERCENTS} label={(percent) => `${percent}%`} onPick={(budgetWarnPercent) => onChange({ budgetWarnPercent })} />
              </Row>
              <Row label="NOW">
                {overview ? (
                  <div className="grid gap-1 text-[11.5px] tabular-nums select-text">
                    {lines.length === 0 && <span className="text-muted">No budget is set. Today est. {usd(overview.today.cost, overview.today.costPartial)} · this month est. {usd(overview.calendarMonth.cost, overview.calendarMonth.costPartial)}</span>}
                    {lines.map((line) => (
                      <span key={line.period} className={line.level === 'crit' ? 'text-red' : line.level === 'warn' ? 'text-amber' : undefined}>{budgetText(line)}</span>
                    ))}
                  </div>
                ) : (
                  <span className="text-[11.5px] text-muted">The usage index has not answered yet.</span>
                )}
                <p className={NOTE}>Costs are estimates at API list prices; subscription plans are billed differently.</p>
              </Row>
            </>
          )}

          {section === 'data' && (
            <>
              <Row label="CLAUDE FOLDER" hint="Claude Code's folder. Default: $CLAUDE_CONFIG_DIR, else ~/.claude. A chosen folder must contain projects or sessions. It is only read. Other agent CLIs are listed under AGENTS.">
                <span className={PATH}>{info?.configDir ?? '—'}</span>
                {info?.configDirError && <p className="text-[11px] text-red select-text">The chosen folder is not used: {info.configDirError}</p>}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('plain')} disabled={!link} onClick={() => void act(async () => {
                    const picked = await link!.chooseConfigDir();
                    if (picked) onToast({ ok: true, message: `Reading ${picked}` });
                  })}>
                    CHOOSE FOLDER…
                  </button>
                  <button type="button" className={button('quiet')} disabled={!link || !info?.prefs.configDir} onClick={() => void act(() => link!.resetConfigDir(), 'Reading the default Claude Code folder.')}>USE DEFAULT</button>
                </div>
              </Row>
              <Row label="USAGE INDEX" hint="A cache in the app's own data folder, never inside an agent CLI's folder. Rebuilding reads every transcript again.">
                <span className={PATH}>{info?.usageCache ?? '—'}</span>
                <span className="text-[11px] text-muted tabular-nums">
                  {bytesLabel(progress?.cacheBytes ?? info?.usageCacheBytes ?? 0)} · {progress ? `${progress.indexedFiles} transcripts` : '…'}
                  {progress?.running ? ` · ${progressLabel(progress)}` : ''}
                </span>
                {progress?.error && <p className="text-[11px] text-red select-text">{progress.error}</p>}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('plain')} disabled={!link || progress?.running} onClick={() => void act(() => link!.rebuildUsage(), 'Rebuilding the usage index in the background.')}>REBUILD INDEX</button>
                </div>
              </Row>
              <Row label="TRASH" hint="Deleted skills and agents are moved here, next to where they were. Nothing is deleted for good.">
                {info && info.trashDirs.length === 0 && <span className="text-[11px] text-muted">Nothing has been deleted yet.</span>}
                {info?.trashDirs.map((dir) => <span key={dir} className={PATH}>{dir}</span>)}
                <div className="flex flex-wrap gap-1.5">
                  <button type="button" className={button('plain')} disabled={!link || !info?.trashDirs.length} onClick={() => void act(() => link!.openTrash())}>OPEN TRASH FOLDER</button>
                </div>
              </Row>
              <Row label="PRICES" hint="API list prices in US dollars per million tokens, as used for every estimate. Read-only: the list is part of the app. “—” means the vendor does not bill cache writes.">
                {prices ? (
                  <div className="grid w-full grid-cols-[minmax(0,1fr)_repeat(5,auto)] gap-x-4 gap-y-[3px] text-[10.5px] tabular-nums select-text" role="table" aria-label="Price list">
                    {['MODEL', 'IN', 'OUT', 'CACHE RD', 'WR 5M', 'WR 1H'].map((head, column) => (
                      <span key={head} className={cx(caption, column > 0 && 'text-right')}>{head}</span>
                    ))}
                    {prices.flatMap((row) => [
                      <span key={row.model} className="truncate" title={row.longAbove === null ? row.model : `${row.model}: prices for requests over ${row.longAbove.toLocaleString('en-US')} input tokens`}>{priceModel(row)}</span>,
                      ...[row.input, row.output, row.cacheRead, row.cacheWrite5m, row.cacheWrite1h].map((value, column) => (
                        <span key={`${row.model}-${column}`} className={cx('text-right', value === null && 'text-muted')} title={value === null ? NO_CACHE_WRITE : undefined}>{priceCell(value)}</span>
                      )),
                    ])}
                  </div>
                ) : (
                  <span className="text-[11px] text-muted">{link ? 'Reading the price list…' : 'Shown in the desktop app.'}</span>
                )}
              </Row>
            </>
          )}

          {section === 'agents' && (
            <>
              <p className={cx(NOTE, 'pb-1.5')}>A tool that is off is not read at all: no sessions, usage or skills. Claude Code&apos;s folder is chosen under DATA.</p>
              {!providers && <p className="text-[11px] text-muted">{link ? 'Waiting for the first snapshot…' : 'Shown in the desktop app.'}</p>}
              {providers?.map((provider) => {
                const enabled = agentEnabled(provider);
                return (
                  <div key={provider.id} className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-0.5 border-b border-line py-2 last:border-b-0">
                    <AgentGlyph agent={provider.id} />
                    <div className="grid min-w-0 gap-0.5">
                      <span className="flex min-w-0 items-baseline gap-2">
                        <span className="truncate text-[12px]">{agentLabel(provider.id)}</span>
                        <span className={cx('shrink-0 text-[10px] tracking-[0.1em]', provider.found ? 'text-phosphor-dim' : 'text-muted')}>{provider.found ? 'FOUND' : 'NOT FOUND'}</span>
                        {enabled && provider.found && <span className="shrink-0 text-[10px] text-muted tabular-nums">{provider.sessions} running</span>}
                      </span>
                      {provider.dataDir ? <MiddleEllipsis text={provider.dataDir} className="text-[10.5px] text-muted select-text" /> : <span className="text-[10.5px] text-muted">No data folder known</span>}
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
              <Row label="VERSION">
                <span className="font-display text-[13px] tracking-[0.2em] text-phosphor">{info ? `${info.name} v${info.version}` : 'AGENT-DASH'}</span>
                <p className={NOTE}>A desktop dashboard for local coding-agent sessions. It only reads the agent CLIs&apos; folders; the one thing it moves is a Claude Code skill or agent you delete, into a trash folder.</p>
              </Row>
              <Row label="UPDATES" hint="Asks GitHub for the latest release when you press the button. Nothing is downloaded or installed.">
                <div className="flex flex-wrap items-center gap-1.5">
                  <button type="button" className={button('plain')} disabled={!info || update === 'checking'} onClick={() => {
                    if (!info) return;
                    setUpdate('checking');
                    void checkForUpdate(info.version).then(setUpdate);
                  }}>
                    {update === 'checking' ? 'CHECKING…' : 'CHECK FOR UPDATES'}
                  </button>
                  {update && update !== 'checking' && update.state === 'available' && <button type="button" className={button('on')} onClick={() => void act(() => link!.openLink('releases'))}>OPEN RELEASES</button>}
                </div>
                {update && update !== 'checking' && <p className={cx('text-[11px] select-text', update.state === 'error' ? 'text-red' : update.state === 'available' ? 'text-phosphor' : 'text-muted')} role="status">{update.message}</p>}
              </Row>
              <Row label="LINKS" hint="Opens in your browser.">
                <div className="flex flex-wrap gap-1.5">
                  {LINKS.map(([id, label]) => (
                    <button key={id} type="button" className={button('quiet')} disabled={!link} onClick={() => void act(() => link!.openLink(id))}>{label}</button>
                  ))}
                </div>
              </Row>
              <Row label="APP DATA" hint="Preferences, the window's place and the usage index.">
                <span className={PATH}>{info?.dataDir ?? '—'}</span>
              </Row>
            </>
          )}
        </div>
      </div>
      <div className="mt-1 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3">
        <div className="flex flex-wrap items-center gap-1.5">
          {confirmReset ? (
            <>
              <button type="button" className={button('crit')} onClick={resetAll}>RESET EVERYTHING</button>
              <button type="button" className={button('quiet')} onClick={() => setConfirmReset(false)}>KEEP</button>
              <span className={NOTE}>All sections, launch at login, the chosen folder and the agents that are off go back to their defaults.</span>
            </>
          ) : (
            <button type="button" className={button('quiet')} onClick={() => setConfirmReset(true)}>RESET TO DEFAULTS</button>
          )}
        </div>
        <button type="button" className={button('on')} onClick={onClose}>DONE</button>
      </div>
    </Dialog>
  );
}
