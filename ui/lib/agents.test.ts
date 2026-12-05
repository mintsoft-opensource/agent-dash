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
const light = block(":root[data-mode='light']");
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

  it('keeps text tints at 4.5:1 and status colours at 3:1 on the backgrounds of both modes', () => {
    for (const [mode, vars] of [['dark', dark], ['light', light]] as const) {
      const backgrounds = [vars.bg, vars.surface];
      const text = ['fg', 'muted', ...Object.keys(vars).filter((name) => name.startsWith('agent-'))];
      for (const name of text) for (const bg of backgrounds) expect(contrast(vars[name], bg), `${mode} ${name} on ${bg}`).toBeGreaterThanOrEqual(4.5);
      for (const name of ['phosphor', 'amber', 'work', 'red', 'ok']) for (const bg of backgrounds) expect(contrast(vars[name], bg), `${mode} ${name} on ${bg}`).toBeGreaterThanOrEqual(3);
    }
  });
});
