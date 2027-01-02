import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, STYLES, STYLE_INFO, sanitize } from './settings';

const root = join(__dirname, '..');
const css = readFileSync(join(root, 'app', 'globals.css'), 'utf8');

/** The custom properties of the first rule with exactly this selector; none when there is no such rule. */
function block(selector: string): Record<string, string> {
  const start = css.indexOf(`\n${selector} {`);
  if (start < 0) return {};
  const body = css.slice(css.indexOf('{', start) + 1, css.indexOf('}', start));
  return Object.fromEntries([...body.matchAll(/--([a-z0-9-]+):\s*([^;]+);/g)].map((match) => [match[1], match[2].trim()]));
}

type Rgb = [number, number, number];

/** A colour as the browser resolves it: a hex value, a `var()`, or an opaque `color-mix` of two of them in sRGB. */
function resolve(value: string, vars: Record<string, string>): Rgb {
  if (/^#[0-9a-f]{6}$/.test(value)) return [1, 3, 5].map((at) => parseInt(value.slice(at, at + 2), 16)) as Rgb;
  const name = /^var\(--([a-z0-9-]+)\)$/.exec(value);
  if (name) return resolve(vars[name[1]], vars);
  const mix = /^color-mix\(in srgb, (var\(--[a-z0-9-]+\)) ([\d.]+)%, (var\(--[a-z0-9-]+\))\)$/.exec(value);
  if (!mix) throw new Error(`cannot resolve ${value}`);
  const [a, b, share] = [resolve(mix[1], vars), resolve(mix[3], vars), Number(mix[2]) / 100];
  return a.map((channel, index) => channel * share + b[index] * (1 - share)) as Rgb;
}

function luminance(rgb: Rgb): number {
  const [r, g, b] = rgb.map((channel) => channel / 255).map((value) => (value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

const dark = block(':root');
const light = { ...dark, ...block(":root[data-mode='light']") };
const COLOURS: [string, 'dark' | 'light', Record<string, string>][] = [
  ['dark', 'dark', dark],
  ['light', 'light', light],
  ...['amber', 'matrix'].flatMap((theme): [string, 'dark' | 'light', Record<string, string>][] => [
    [`dark ${theme}`, 'dark', { ...dark, ...block(`:root[data-theme='${theme}']`) }],
    [`light ${theme}`, 'light', { ...light, ...block(`:root[data-mode='light'][data-theme='${theme}']`) }],
  ]),
  ...['cyan', 'magenta', 'silver'].flatMap((accent): [string, 'dark' | 'light', Record<string, string>][] => [
    [`dark ${accent}`, 'dark', { ...dark, ...block(`:root[data-accent='${accent}']`) }],
    [`light ${accent}`, 'light', { ...light, ...block(`:root[data-mode='light'][data-accent='${accent}']`) }],
  ]),
];
const styleBlock = (style: string) => block(`:root[data-style='${style}']`);
const surfaceBlock = (style: string, mode: string) => block(`:root[data-mode='${mode}'][data-style='${style}'][data-theme]`);

describe('design styles', () => {
  it('offers three, keeps a chosen one and falls back to the classic look', () => {
    expect(STYLES).toEqual(['classic', 'terminal', 'soft']);
    expect(DEFAULT_SETTINGS.style).toBe('classic');
    expect(sanitize({ style: 'terminal' }).style).toBe('terminal');
    expect(sanitize({ style: 'neon' }).style).toBe('classic');
    expect(sanitize({ theme: 'amber' }).style).toBe('classic');
    for (const style of STYLES) expect(STYLE_INFO[style].label && STYLE_INFO[style].hint, style).toBeTruthy();
  });

  it('sets the shape and the type of every style that is not the default', () => {
    for (const style of STYLES.filter((name) => name !== 'classic')) {
      for (const token of ['radius-xs', 'radius-sm', 'radius-md', 'radius-lg', 'radius-track', 'radius-pill', 'font-sans', 'font-num']) expect(styleBlock(style)[token], `${style}: ${token}`).toBeTruthy();
    }
  });

  it('keeps every text and status colour at 4.5:1 on the surfaces of every style, in every theme, accent and mode', () => {
    for (const style of STYLES) {
      for (const [scheme, mode, colours] of COLOURS) {
        const vars = { ...colours, ...surfaceBlock(style, mode) };
        const text = ['fg', 'soft', 'muted', 'phosphor', 'amber', 'work', 'red', 'ok', 'ice', 'pink', ...Object.keys(vars).filter((name) => name.startsWith('agent-'))];
        for (const name of text) {
          for (const surface of ['bg', 'panel', 'raised']) {
            expect(contrast(resolve(vars[name], vars), resolve(vars[surface], vars)), `${style}, ${scheme}: ${name} on ${surface}`).toBeGreaterThanOrEqual(4.5);
          }
        }
      }
    }
  });

  it('keeps the label of a chosen segment readable where a style draws its own', () => {
    const lit = 'color-mix(in srgb, var(--fg) 18%, var(--bg))';
    expect(css).toContain(`&[data-mode='dark'] .segment-on {\n    background: ${lit};`);
    for (const [scheme, mode, vars] of COLOURS) {
      expect(contrast(resolve(vars.bg, vars), resolve(vars.phosphor, vars)), `terminal, ${scheme}`).toBeGreaterThanOrEqual(4.5);
      if (mode === 'dark') for (const name of ['fg', 'soft', 'phosphor']) expect(contrast(resolve(vars[name], vars), resolve(lit, vars)), `soft, ${scheme}: ${name}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('leaves no corner in a component that a style cannot change', () => {
    const components = join(root, 'components');
    for (const file of readdirSync(components).filter((name) => name.endsWith('.tsx'))) {
      expect(readFileSync(join(components, file), 'utf8').match(/rounded(-[a-z]+)?-\[[^\]]+\]/g) ?? [], file).toEqual([]);
    }
  });
});
