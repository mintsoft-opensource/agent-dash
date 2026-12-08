import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { AGENTS, agentLabel, agentShort } from './agents';

const root = join(__dirname, '..');
const css = readFileSync(join(root, 'app', 'globals.css'), 'utf8');
const iconSet = readFileSync(join(root, 'components', 'icon-set.tsx'), 'utf8');

/** The custom properties of the first rule with exactly this selector. */
function block(selector: string): Record<string, string> {
  const start = css.indexOf(`\n${selector} {`);
  if (start < 0) throw new Error(`no rule for ${selector}`);
  const body = css.slice(css.indexOf('{', start) + 1, css.indexOf('}', start));
  return Object.fromEntries([...body.matchAll(/--([a-z0-9-]+):\s*([^;]+);/g)].map((match) => [match[1], match[2].trim()]));
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255).map((value) => (value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

const dark = block(':root');
const light = { ...dark, ...block(":root[data-mode='light']") };
/** Every colour scheme the settings can produce: a theme or an accent, in either mode. */
const SCHEMES: [string, Record<string, string>][] = [
  ['dark', dark],
  ['light', light],
  ...['amber', 'matrix'].flatMap((theme): [string, Record<string, string>][] => [
    [`dark ${theme}`, { ...dark, ...block(`:root[data-theme='${theme}']`) }],
    [`light ${theme}`, { ...light, ...block(`:root[data-mode='light'][data-theme='${theme}']`) }],
  ]),
  ...['cyan', 'magenta', 'silver'].flatMap((accent): [string, Record<string, string>][] => [
    [`dark ${accent}`, { ...dark, ...block(`:root[data-accent='${accent}']`) }],
    [`light ${accent}`, { ...light, ...block(`:root[data-mode='light'][data-accent='${accent}']`) }],
  ]),
];
const glyphs = [...iconSet.slice(iconSet.indexOf('export const AGENT_ICONS')).matchAll(/^ {2}'([a-z-]+)':/gm)].map((match) => match[1]);

describe('agents', () => {
  it('names every agent and falls back to the id', () => {
    expect(agentLabel('claude')).toBe('Claude Code');
    expect(agentShort('codex')).toBe('Codex');
    expect(agentLabel('something-new')).toBe('something-new');
    expect(agentLabel('')).toBe('Unknown agent');
    expect(new Set(AGENTS.map((agent) => agent.id)).size).toBe(AGENTS.length);
  });

  it('has a monogram and a tint in both modes for every agent, and for the unknown one', () => {
    for (const id of [...AGENTS.map((agent) => agent.id), 'unknown']) {
      expect(glyphs, `glyph of ${id}`).toContain(id);
      expect(dark[`agent-${id}`], `dark tint of ${id}`).toMatch(/^#[0-9a-f]{6}$/);
      expect(light[`agent-${id}`], `light tint of ${id}`).toMatch(/^#[0-9a-f]{6}$/);
    }
    expect(glyphs.length).toBe(AGENTS.length + 1);
  });

  it('keeps every text and status colour at 4.5:1 on the three surfaces of every theme, accent and mode', () => {
    for (const [scheme, vars] of SCHEMES) {
      const surfaces = [vars.bg, vars.panel, vars.raised];
      const text = ['fg', 'soft', 'muted', 'phosphor', 'amber', 'work', 'red', 'ok', 'ice', 'pink', ...Object.keys(vars).filter((name) => name.startsWith('agent-'))];
      for (const name of text) for (const surface of surfaces) expect(contrast(vars[name], surface), `${scheme}: ${name} on ${surface}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('uses the brand palette for the default dark theme', () => {
    const palette = JSON.parse(readFileSync(join(root, '..', 'assets', 'brand', 'palette.json'), 'utf8')) as { backgrounds: Record<string, string>; tokens: Record<string, { hex: string }> };
    expect([dark.bg, dark.panel, dark.raised]).toEqual([palette.backgrounds.base, palette.backgrounds.surface, palette.backgrounds.raised]);
    expect([dark.fg, dark.soft, dark.muted]).toEqual([palette.tokens.text.hex, palette.tokens.textSecondary.hex, palette.tokens.textMuted.hex]);
    expect([dark.phosphor, dark.work, dark.amber, dark.red, dark.ok]).toEqual([palette.tokens.phosphor.hex, palette.tokens.working.hex, palette.tokens.waiting.hex, palette.tokens.error.hex, palette.tokens.ok.hex]);
  });
});
