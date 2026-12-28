/** The agent CLIs the app knows a mark and a name for. `id` is the `agent` of a session and the name of its glyph. */
export interface AgentName {
  id: string;
  /** Full product name, for tooltips and settings. */
  label: string;
  /** One word, for chips and narrow columns. */
  short: string;
}

export const AGENTS: AgentName[] = [
  { id: 'claude', label: 'Claude Code', short: 'Claude' },
  { id: 'codex', label: 'Codex CLI', short: 'Codex' },
  { id: 'qwen', label: 'Qwen Code', short: 'Qwen' },
  { id: 'gemini', label: 'Gemini CLI', short: 'Gemini' },
  { id: 'antigravity', label: 'Antigravity', short: 'Antigravity' },
  { id: 'cline', label: 'Cline CLI', short: 'Cline' },
  { id: 'opencode', label: 'opencode', short: 'opencode' },
  { id: 'goose', label: 'Goose', short: 'Goose' },
  { id: 'crush', label: 'Crush', short: 'Crush' },
  { id: 'copilot', label: 'Copilot CLI', short: 'Copilot' },
  { id: 'droid', label: 'Factory Droid', short: 'Droid' },
  { id: 'pi', label: 'pi', short: 'pi' },
  { id: 'roo', label: 'Roo Code CLI', short: 'Roo' },
  { id: 'continue', label: 'Continue CLI', short: 'Continue' },
  { id: 'amp', label: 'Amp', short: 'Amp' },
  { id: 'kiro', label: 'Kiro CLI', short: 'Kiro' },
  { id: 'cursor', label: 'Cursor CLI', short: 'Cursor' },
  { id: 'aider', label: 'Aider', short: 'Aider' },
];

const BY_ID = new Map(AGENTS.map((agent) => [agent.id, agent]));

/** The agent's product name; an id the app has no name for is shown as it is. */
export function agentLabel(id: string): string {
  return BY_ID.get(id)?.label ?? (id || 'Unknown agent');
}

export function agentShort(id: string): string {
  return BY_ID.get(id)?.short ?? (id || 'unknown');
}
