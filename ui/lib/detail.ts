import { totalTokens } from './format';
import type { Session, Subagent, Usage } from './types';

export interface Recap {
  label: 'RECAP' | 'LAST PROMPT';
  text: string;
}

/** One line that says what the session is about: Claude Code's own recap if it wrote one, else the last prompt. */
export function recap(session: Pick<Session, 'awaySummary' | 'lastPrompt'>): Recap | null {
  if (session.awaySummary) return { label: 'RECAP', text: session.awaySummary };
  if (session.lastPrompt) return { label: 'LAST PROMPT', text: session.lastPrompt };
  return null;
}

/** `bypassPermissions` → `bypass permissions`. Unknown modes are shown the same way instead of being hidden. */
export function modeLabel(mode: string | null): string | null {
  const text = mode?.trim();
  if (!text) return null;
  return text.replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').toLowerCase();
}

/** The agent type, or the transcript's id when Claude Code left no `meta.json`. */
export function subagentName(subagent: Pick<Subagent, 'id' | 'agentType'>): string {
  return subagent.agentType?.trim() || subagent.id;
}

export interface SubagentTotals {
  usage: Usage;
  tokens: number;
  cost: number | null;
  costPartial: boolean;
  running: number;
}

export function subagentTotals(subagents: Subagent[]): SubagentTotals {
  const usage: Usage = { input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 };
  let cost: number | null = null;
  let costPartial = false;
  for (const subagent of subagents) {
    usage.input += subagent.usage.input;
    usage.output += subagent.usage.output;
    usage.cacheRead += subagent.usage.cacheRead;
    usage.cacheWrite5m += subagent.usage.cacheWrite5m;
    usage.cacheWrite1h += subagent.usage.cacheWrite1h;
    if (subagent.cost !== null) cost = (cost ?? 0) + subagent.cost;
    costPartial ||= subagent.costPartial || (subagent.cost === null && totalTokens(subagent.usage) > 0);
  }
  return { usage, tokens: totalTokens(usage), cost, costPartial, running: subagents.filter((subagent) => subagent.state === 'running').length };
}
