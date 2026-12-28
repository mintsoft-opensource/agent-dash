import type { Settings } from './settings';

/** What the app's refresh loop decides notifications with; Rust checks it again (`set_notify_prefs`). */
export interface NotifyPrefs {
  notifyWaiting: boolean;
  notifyFinished: boolean;
  notifyErrors: boolean;
  notifyCost: boolean;
  notifyBudget: boolean;
  notifyQuiet: boolean;
  notifyLimit: boolean;
  quietMinutes: number;
  minBusySec: number;
  errorStreak: number;
  costThreshold: number;
  quietHours: boolean;
  quietFrom: string;
  quietTo: string;
  budgetDaily: number;
  budgetMonthly: number;
  budgetWarnPercent: number;
  agentBudgets: Record<string, AgentBudget>;
}

/** US dollars; 0 means no budget for that period. */
export interface AgentBudget {
  daily: number;
  monthly: number;
}

export type BudgetLevel = 'ok' | 'warn' | 'crit';

/** One budget that is set, as Rust measured it. */
export interface BudgetLine {
  /** The agent the budget is for; null for everything. */
  agent: string | null;
  period: 'today' | 'month';
  key: string;
  spent: number;
  limit: number;
  ratio: number;
  level: BudgetLevel;
  /** "Today's est. $12.30 of $50.00 budget (25%)". */
  text: string;
}

export interface BudgetStatus {
  lines: BudgetLine[];
  /** The worst level of `lines`; null when no budget is set. */
  level: BudgetLevel | null;
  /** The plan limits the CLIs last reported. */
  limits: LimitLine[];
}

/** One window of a plan limit, as the CLI last reported it and Rust judged it. */
export interface LimitLine {
  agent: string;
  id: string;
  slot: 'primary' | 'secondary';
  /** "weekly", "5-hour". */
  window: string;
  windowMinutes: number | null;
  /** Null once the window started over and nothing newer was reported. */
  usedPercent: number | null;
  resetsAt: number | null;
  reportedAt: number;
  level: BudgetLevel;
  /** "Codex CLI weekly limit". */
  label: string;
  /** "Codex CLI weekly limit: 43% used". */
  text: string;
}

const LEVEL_RANK: Record<BudgetLevel, number> = { ok: 0, warn: 1, crit: 2 };

/** The limit closest to its end, among those whose use is known. */
export function worstLimit(limits: LimitLine[]): LimitLine | null {
  const known = limits.filter((line) => line.usedPercent !== null);
  return known.sort((a, b) => LEVEL_RANK[b.level] - LEVEL_RANK[a.level] || (b.usedPercent ?? 0) - (a.usedPercent ?? 0))[0] ?? null;
}

/** The part of the settings Rust decides notifications and budgets with. */
export function notifyPrefs(settings: Settings): NotifyPrefs {
  return {
    notifyWaiting: settings.notifyWaiting,
    notifyFinished: settings.notifyFinished,
    notifyErrors: settings.notifyErrors,
    notifyCost: settings.notifyCost,
    notifyBudget: settings.notifyBudget,
    notifyQuiet: settings.notifyQuiet,
    notifyLimit: settings.notifyLimit,
    quietMinutes: settings.quietMinutes,
    minBusySec: settings.minBusySec,
    errorStreak: settings.errorStreak,
    costThreshold: settings.costThreshold,
    quietHours: settings.quietHours,
    quietFrom: settings.quietFrom,
    quietTo: settings.quietTo,
    budgetDaily: settings.budgetDaily,
    budgetMonthly: settings.budgetMonthly,
    budgetWarnPercent: settings.budgetWarnPercent,
    agentBudgets: settings.agentBudgets,
  };
}

/** The tooltip of Today on the Sessions tab, or undefined when no budget is set. */
export function budgetTitle(status: BudgetStatus | null): string | undefined {
  return status?.lines.length ? `${status.lines.map((line) => line.text).join(' · ')}. Estimate at API prices.` : undefined;
}
