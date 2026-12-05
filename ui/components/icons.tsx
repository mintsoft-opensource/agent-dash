/**
 * Every icon and mark the app draws. Components ask for an icon by name; the drawings themselves are generated
 * from `assets/brand/{ui,agents}/*.svg` into `icon-set.tsx` (`node assets/brand/build-icons.mjs`).
 */
import type { CSSProperties } from 'react';
import { agentLabel } from '@/lib/agents';
import { AGENT_ICONS, UI_ICONS } from './icon-set';

export type IconName = keyof typeof UI_ICONS;
type AgentIcon = keyof typeof AGENT_ICONS;

const FRAME = { viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 1.75, strokeLinecap: 'round', strokeLinejoin: 'round' } as const;
const INLINE = 'inline-block shrink-0 align-[-0.22em]';

function box(size: number | string, style?: CSSProperties): CSSProperties {
  return { width: size, height: size, ...style };
}

interface IconProps {
  name: IconName;
  /** With `label` the icon is announced; without it the icon is decoration next to a text or inside a labelled button. */
  label?: string;
  /** Edge length: CSS pixels as a number, or any CSS length. Follows the text size when left out. */
  size?: number | string;
  className?: string;
  style?: CSSProperties;
}

export function Icon({ name, label, size = '1.25em', className, style }: IconProps) {
  return (
    <svg {...FRAME} className={`${INLINE} ${className ?? ''}`} style={box(size, style)} role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {label && <title>{label}</title>}
      {UI_ICONS[name]}
    </svg>
  );
}

/** Smallest size an agent monogram is drawn at; below it the two-letter marks stop being readable. */
export const AGENT_GLYPH_MIN = 16;

/**
 * The monogram of the agent CLI a session belongs to, in that agent's tint. The agent's name is the tooltip and the
 * accessible name, so the mark never stands alone. An agent without its own mark gets the neutral "unknown" one.
 */
export function AgentGlyph({ agent, size = AGENT_GLYPH_MIN, className }: { agent: string; size?: number; className?: string }) {
  const known = agent in AGENT_ICONS ? (agent as AgentIcon) : 'unknown';
  const label = agentLabel(agent);
  return (
    <svg {...FRAME} className={`${INLINE} ${className ?? ''}`} style={box(Math.max(AGENT_GLYPH_MIN, size), { color: `var(--agent-${known})` })} role="img" aria-label={label}>
      <title>{label}</title>
      {AGENT_ICONS[known]}
    </svg>
  );
}

/** The fold marker in front of a heading that opens and closes. */
export function Chevron({ open, className }: { open: boolean; className?: string }) {
  return <Icon name={open ? 'chevron-down' : 'chevron-right'} size="1.1em" className={className} />;
}

/** The app's mark: an open dial, its needle, and the three points below it that the icon, tray and wordmark share. */
export function Logo({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 32 32" className={className} aria-hidden>
      <g fill="none" stroke="var(--color-phosphor)" strokeWidth={2.5} strokeLinecap="round">
        <path d="M7.5 24.5a12 12 0 1 1 17 0" />
        <path d="M16 16l6-6" />
      </g>
      <circle cx="16" cy="16" r="2" fill="var(--color-fg)" />
      <g fill="var(--color-work)">
        <circle cx="9" cy="24" r="1.5" />
        <circle cx="16" cy="27" r="1.5" />
        <circle cx="23" cy="24" r="1.5" />
      </g>
    </svg>
  );
}

/** "AGENT-DASH" in the brand's own path-drawn letters (no font), in currentColor. */
export function Wordmark({ className }: { className?: string }) {
  return (
    <svg viewBox="50 4 363 36" className={className} fill="none" stroke="currentColor" strokeWidth={3} strokeLinecap="round" strokeLinejoin="round" role="img" aria-label="AGENT-DASH">
      <path transform="translate(53 7)" d="M0 30V8L9 0H15L24 8V30M0 17H24" />
      <path transform="translate(90 7)" d="M24 5L19 0H5L0 5V25L5 30H24V17H14" />
      <path transform="translate(127 7)" d="M24 0H0V30H24M0 15H19" />
      <path transform="translate(164 7)" d="M0 30V0L24 30V0" />
      <path transform="translate(201 7)" d="M0 0H24M12 0V30" />
      <path transform="translate(238 7)" d="M3 15H21" />
      <path transform="translate(275 7)" d="M0 0H16L24 8V22L16 30H0Z" />
      <path transform="translate(312 7)" d="M0 30V8L9 0H15L24 8V30M0 17H24" />
      <path transform="translate(349 7)" d="M24 0H5L0 5V10L5 15H19L24 20V25L19 30H0" />
      <path transform="translate(386 7)" d="M0 0V30M24 0V30M0 15H24" />
    </svg>
  );
}
