export interface Usage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
}

export interface Session {
  pid: number;
  sessionId: string;
  name: string;
  title: string | null;
  cwd: string;
  branch: string | null;
  status: string;
  statusSince: number | null;
  startedAt: number | null;
  version: string | null;
  kind: string | null;
  entrypoint: string | null;
  model: string | null;
  usage: Usage;
  cost: number | null;
  costPartial: boolean;
  contextTokens: number | null;
  contextWindow: number;
  lastActivity: number | null;
  prompts: number;
  tools: number;
  toolErrors: number;
  errorStreak: number;
  subagents: number;
  subagentUsage: Usage;
  subagentCost: number | null;
  subagentCostPartial: boolean;
  permissionMode: string | null;
  effort: string | null;
  awaySummary: string | null;
  lastPrompt: string | null;
  transcript: boolean;
}

export type SubagentState = 'running' | 'finished' | 'unknown';

export interface Subagent {
  id: string;
  agentType: string | null;
  description: string | null;
  model: string | null;
  usage: Usage;
  cost: number | null;
  costPartial: boolean;
  state: SubagentState;
  lastActivity: number | null;
}

export interface Snapshot {
  at: number;
  configDir: string | null;
  found: boolean;
  sessions: Session[];
}

export type TimelineKind = 'prompt' | 'reply' | 'tool' | 'compact' | 'done';

export interface TimelineEvent {
  at: number | null;
  kind: TimelineKind;
  text: string;
  turn: number;
  error: boolean;
  durationMs: number | null;
}

export type OpenTarget = 'terminal' | 'folder';
export type LinkStatus = 'connecting' | 'online' | 'offline';

export type ExtensionKind = 'skill' | 'agent';
export type ExtensionScope = 'user' | 'project' | 'plugin';

export interface Extension {
  id: string;
  kind: ExtensionKind;
  name: string;
  description: string | null;
  scope: ExtensionScope;
  owner: string;
  path: string;
  linkTarget: string | null;
  removable: boolean;
}

export interface TrashItem {
  id: string;
  kind: ExtensionKind;
  name: string;
  owner: string;
  deletedAt: number;
  restoreTo: string;
  restorable: boolean;
}
