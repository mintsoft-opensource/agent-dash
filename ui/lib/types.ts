export interface Usage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
}

export interface Session {
  /** The agent CLI the session belongs to (`claude`, `codex`, …): a provider id. */
  agent: string;
  /** `<agent>:<session id>`: the identity of a running session everywhere in the app. */
  key: string;
  /** Null for tools whose sessions are not tied to a process the app can see. */
  pid: number | null;
  /** The tool's own id; for display and search only. */
  sessionId: string;
  name: string;
  title: string | null;
  cwd: string;
  branch: string | null;
  status: string;
  /** The monitor guessed the status from the session file instead of reading it from the tool. */
  statusInferred: boolean;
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
  /** The command that continues the session; null for tools that have none. */
  resumeCommand: string | null;
  /** Why the session may need the user: it asked for input, or it is working but wrote nothing for a while. */
  attention: 'input' | 'quiet' | null;
  /** On a quiet session: when it last did something. */
  quietSince: number | null;
  /** The tool call the turn has waited for the longest. */
  runningTool: string | null;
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

/** An agent CLI the app knows, in display order. */
export interface ProviderInfo {
  id: string;
  /** The tool's data folder exists on this machine. */
  found: boolean;
  /** Where the tool keeps its data, whether or not the folder exists. */
  dataDir: string | null;
  /** Switched on in the settings; a tool that is off is not read at all. */
  enabled: boolean;
  /** Running sessions in this snapshot. */
  sessions: number;
}

export interface Snapshot {
  at: number;
  configDir: string | null;
  /** At least one enabled provider was found. */
  found: boolean;
  providers: ProviderInfo[];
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
export type LinkStatus = 'connecting' | 'online' | 'stale' | 'offline';

export type ExtensionKind = 'skill' | 'agent';
export type ExtensionScope = 'user' | 'project' | 'plugin';

export interface Extension {
  id: string;
  /** The agent CLI this entry was found under. */
  agent: string;
  /** Every agent CLI that loads it: more than one for a skill in a folder several tools share. */
  usedBy: string[];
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

/** How fast the session spends, estimated at API prices. */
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

/** An ended session read once: the detail page's data and the session it is about (status `ended`, no pid). */
export interface EndedDetail extends SessionDetailData {
  session: Session;
}

export interface RecentSession {
  agent: string;
  /** `<agent>:<session id>`. */
  key: string;
  sessionId: string;
  project: string;
  name: string;
  prompt: string;
  at: number;
  prompts: number;
  title: string | null;
  /** `false` when the transcript file is gone, so the session can no longer be resumed. */
  transcript: boolean;
  /** The command that continues the session; null for tools that have none. */
  resumeCommand: string | null;
}

/** Preferences Rust keeps, because it needs them before the page has loaded. */
export interface WindowPrefs {
  /** Claude Code folder chosen instead of the default one. */
  configDir: string | null;
  startMinimized: boolean;
  closeToTray: boolean;
  alwaysOnTop: boolean;
  /** Ids of the agent CLIs that are switched off. */
  disabledAgents: string[];
  /** Prices the user set, by price list line. */
  prices: Record<string, CustomPrice>;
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
export interface CustomPrice {
  input: number;
  output: number;
  cacheRead: number;
  /** Null where the vendor does not bill cache writes. */
  cacheWrite5m: number | null;
  cacheWrite1h: number | null;
}

export interface PriceRow extends CustomPrice {
  /** The model id; a long-context line ends with `[long]`. */
  model: string;
  /** On a long-context line: the input tokens a request must exceed for these prices to apply. */
  longAbove: number | null;
  /** The user set these prices. */
  custom: boolean;
  /** The app has a price of its own for this line. */
  builtIn: boolean;
}

export type AppLinkId = 'repository' | 'releases' | 'issues';
