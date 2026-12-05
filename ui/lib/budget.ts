import { usd } from './format';
import type { Notice } from './notify';

export type BudgetLevel = 'ok' | 'warn' | 'crit';
export type BudgetPeriod = 'today' | 'month';

export interface BudgetLine {
  period: BudgetPeriod;
  /** The local day or month the spending belongs to, so a new day starts over. */
  key: string;
  spent: number;
  limit: number;
  /** Spent as a share of the limit, 0–1 and beyond. */
  ratio: number;
  level: BudgetLevel;
}

export interface BudgetSettings {
  budgetDaily: number;
  budgetMonthly: number;
  budgetWarnPercent: number;
}

interface Spending {
  today: { cost: number | null };
  calendarMonth: { cost: number | null };
}

const RANK: Record<BudgetLevel, number> = { ok: 0, warn: 1, crit: 2 };
const NAME: Record<BudgetPeriod, string> = { today: "Today's", month: "This month's" };

/** `warn` from the warning percentage of a budget, `crit` once it is used up. No budget is always `ok`. */
export function budgetLevel(spent: number, limit: number, warnPercent: number): BudgetLevel {
  if (!(limit > 0)) return 'ok';
  if (spent >= limit) return 'crit';
  return spent >= (limit * warnPercent) / 100 ? 'warn' : 'ok';
}

/** One line per budget that is set. `day` is the local day, "YYYY-MM-DD". */
export function budgetLines(spending: Spending | null, settings: BudgetSettings, day: string): BudgetLine[] {
  if (!spending) return [];
  const line = (period: BudgetPeriod, key: string, spent: number, limit: number): BudgetLine => ({ period, key, spent, limit, ratio: spent / limit, level: budgetLevel(spent, limit, settings.budgetWarnPercent) });
  const lines: BudgetLine[] = [];
  if (settings.budgetDaily > 0) lines.push(line('today', day, spending.today.cost ?? 0, settings.budgetDaily));
  if (settings.budgetMonthly > 0) lines.push(line('month', day.slice(0, 7), spending.calendarMonth.cost ?? 0, settings.budgetMonthly));
  return lines;
}

export function worstLevel(lines: BudgetLine[]): BudgetLevel {
  return lines.reduce<BudgetLevel>((worst, line) => (RANK[line.level] > RANK[worst] ? line.level : worst), 'ok');
}

/** "Today's est. $12.30 of $50.00 budget (25%)". */
export function budgetText(line: BudgetLine): string {
  return `${NAME[line.period]} est. ${usd(line.spent)} of ${usd(line.limit)} budget (${Math.round(line.ratio * 100)}%)`;
}

export type BudgetSeen = Partial<Record<BudgetPeriod, { key: string; level: BudgetLevel }>>;

/**
 * Notices for budgets whose level rose since the last look. The first look only records, so a budget that was
 * already passed when the app started stays quiet; a new day or month starts again from `ok`.
 */
export function budgetNotices(seen: BudgetSeen, lines: BudgetLine[]): { seen: BudgetSeen; notices: Notice[] } {
  const next: BudgetSeen = {};
  const notices: Notice[] = [];
  for (const line of lines) {
    const before = seen[line.period];
    const previous = before ? (before.key === line.key ? before.level : 'ok') : null;
    if (previous !== null && RANK[line.level] > RANK[previous]) {
      notices.push({
        kind: 'budget',
        sessionId: '',
        title: line.level === 'crit' ? `${NAME[line.period]} budget is used up` : `${NAME[line.period]} budget is at ${Math.round(line.ratio * 100)}%`,
        body: `${budgetText(line)} · estimate at API list prices`,
      });
    }
    next[line.period] = { key: line.key, level: line.level };
  }
  return { seen: next, notices };
}
