export interface Usage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
}

export interface Session {
  /** The agent CLI the session belongs to; only "claude" for now. */
  agent: string;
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

export interface CostParts {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

export interface ModelUse {
  model: string;
  usage: Usage;
  cost: number | null;
  /** The price list line the estimate uses; null for a model without a known price. */
  price: PriceRow | null;
}

export interface ToolCall {
  name: string;
  /** What the call works on: the command, file or pattern from its input. */
  target: string | null;
  at: number | null;
  failed: boolean;
}

/** The turn that is running, or the last one when the session is idle. */
export interface TurnNow {
  /** 0 before the first prompt. */
  number: number;
  startedAt: number | null;
  /** Set once Claude Code recorded the turn's end, with how long it took. */
  finishedAt: number | null;
  durationMs: number | null;
  toolCalls: number;
  /** Tools the turn is still waiting for, oldest call first. */
  running: string[];
  lastTool: ToolCall | null;
}

export interface ContextBucket {
  at: number;
  /** Size at the end of the bucket. */
  tokens: number;
  /** Largest size seen in the bucket: the size right before a compaction. */
  peak: number;
  compactions: number;
}

export interface Compaction {
  at: number | null;
  before: number | null;
  after: number | null;
}

export interface ToolFailure {
  at: number | null;
  turn: number;
  tool: string;
  text: string;
}

/** How fast the session spends, estimated at API list prices. */
export interface CostPace {
  lastHour: number;
  perActiveHour: number | null;
  today: number;
}

export interface ToolUse {
  name: string;
  calls: number;
  errors: number;
}

export interface FileUse {
  path: string;
  edits: number;
}

export interface TurnStats {
  turns: number;
  timed: number;
  averageMs: number | null;
  longestMs: number | null;
  totalMs: number;
}

export interface ActivityBucket {
  at: number;
  tokens: number;
  output: number;
  cost: number;
}

export interface SessionStats {
  usage: Usage;
  cost: CostParts;
  costPartial: boolean;
  models: ModelUse[];
  tools: ToolUse[];
  toolCalls: number;
  toolErrors: number;
  files: FileUse[];
  filesTotal: number;
  edits: number;
  turns: TurnStats;
  bucketMs: number;
  activity: ActivityBucket[];
  turn: TurnNow;
  /** Context size per bucket, over the same buckets as `activity`. */
  context: ContextBucket[];
  contextWindow: number;
  /** The latest compactions, oldest first, and how many there were in all. */
  compactions: Compaction[];
  compactionCount: number;
  /** The latest failed tool calls, newest first. */
  failures: ToolFailure[];
  pace: CostPace;
}

export interface SessionDetailData {
  stats: SessionStats;
  subagents: Subagent[];
  timeline: TimelineEvent[];
}

export interface RecentSession {
  sessionId: string;
  project: string;
  name: string;
  prompt: string;
  at: number;
  prompts: number;
  title: string | null;
  /** `false` when the transcript file is gone, so the session can no longer be resumed. */
  transcript: boolean;
}

/** Preferences Rust keeps, because it needs them before the page has loaded. */
export interface WindowPrefs {
  /** Claude Code folder chosen instead of the default one. */
  configDir: string | null;
  startMinimized: boolean;
  closeToTray: boolean;
  alwaysOnTop: boolean;
}

export interface AppInfo {
  name: string;
  version: string;
  prefs: WindowPrefs;
  /** The Claude Code folder being read, and the one used when none is chosen. */
  configDir: string | null;
  defaultConfigDir: string | null;
  /** Why the chosen folder is not used any more. */
  configDirError: string | null;
  autostart: boolean;
  /** `false` on a desktop without a tray, where hiding to the tray is not offered. */
  tray: boolean;
  dataDir: string | null;
  usageCache: string | null;
  usageCacheBytes: number;
  trashDirs: string[];
  pausedUntil: number;
}

/** US dollars per million tokens. */
export interface PriceRow {
  model: string;
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
}

export type AppLinkId = 'repository' | 'releases' | 'issues';
