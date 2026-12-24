import type { Settings } from './settings';

/** What the app's refresh loop decides notifications with; Rust checks it again (`set_notify_prefs`). */
export interface NotifyPrefs {
  notifyWaiting: boolean;
  notifyFinished: boolean;
  notifyErrors: boolean;
  notifyCost: boolean;
  notifyBudget: boolean;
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
}

/** The part of the settings Rust decides notifications and budgets with. */
export function notifyPrefs(settings: Settings): NotifyPrefs {
  return {
    notifyWaiting: settings.notifyWaiting,
    notifyFinished: settings.notifyFinished,
    notifyErrors: settings.notifyErrors,
    notifyCost: settings.notifyCost,
    notifyBudget: settings.notifyBudget,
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
