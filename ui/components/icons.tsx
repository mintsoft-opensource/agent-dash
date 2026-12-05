/**
 * Every icon and mark the app draws. Components ask for an icon by name, so the whole set can be replaced here
 * (with SVGs or an asset folder) without touching them.
 */
const GLYPHS = {
  sun: '☀',
  moon: '☾',
  settings: '⚙',
  help: '?',
  warning: '⚠',
  reload: '↻',
  folded: '▸',
  unfolded: '▾',
  ascending: '▲',
  descending: '▼',
  activity: '◉',
  tokens: '▤',
  cost: '$',
  agents: '◈',
  tools: '⚒',
  system: '◫',
} as const;

/** One mark per agent a session can belong to; an agent without its own mark gets the neutral one. */
const AGENT_GLYPHS: Record<string, string> = { claude: '✻' };
const AGENT_FALLBACK = '◆';

export type IconName = keyof typeof GLYPHS;

/** With `label` the icon is announced; without it the icon is decoration next to a text or inside a labelled button. */
export function Icon({ name, label, className }: { name: IconName; label?: string; className?: string }) {
  return (
    <span className={className} role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true} title={label}>
      {GLYPHS[name]}
    </span>
  );
}

/** The mark of the agent a session belongs to. */
export function AgentGlyph({ agent, className }: { agent: string; className?: string }) {
  return (
    <span className={className} role="img" aria-label={`${agent} session`} title={agent}>
      {AGENT_GLYPHS[agent] ?? AGENT_FALLBACK}
    </span>
  );
}

/** The fold marker in front of a heading that opens and closes. */
export function Chevron({ open, className }: { open: boolean; className?: string }) {
  return <Icon name={open ? 'unfolded' : 'folded'} className={`inline-block w-[1ch] tracking-normal ${className ?? ''}`} />;
}

/** The app's mark in the header. */
export function Logo({ className }: { className?: string }) {
  return <div className={`radar relative overflow-hidden rounded-full border border-line-strong ${className ?? ''}`} aria-hidden />;
}
