import { describe, expect, it } from 'vitest';
import {
  collapsedByDefault,
  filterExtensions,
  groupExtensions,
  lastUsedText,
  moveSelection,
  pluginName,
  rowKey,
  sortExtensions,
  usageMap,
  usageOf,
  visibleRows,
  type ExtensionUse,
} from './extensions';
import type { Extension } from './types';

const ext = (name: string, patch: Partial<Extension> = {}): Extension => ({
  id: `/c/${patch.owner ?? 'user'}/${patch.kind ?? 'skill'}/${name}`, kind: 'skill', name, description: null, scope: 'user', owner: 'user', path: `/c/${name}`, linkTarget: null, removable: true, ...patch,
});
const use = (name: string, count: number, lastUsed: number, kind: ExtensionUse['kind'] = 'skill'): ExtensionUse => ({ kind, name, count, lastUsed });

const DAY = 86_400_000;

describe('extension usage', () => {
  it('matches by kind and bare or plugin-qualified name', () => {
    const plugin = ext('deploy', { scope: 'plugin', owner: 'ops@market', removable: false });
    const user = ext('deploy');
    const uses = [use('deploy', 2, 100), use('ops:deploy', 3, 300), use('other:deploy', 9, 900), use('deploy', 7, 700, 'agent')];
    expect(usageOf(plugin, uses)).toEqual({ count: 5, lastUsed: 300 });
    expect(usageOf(user, uses)).toEqual({ count: 2, lastUsed: 100 });
    expect(usageOf(ext('deploy', { kind: 'agent' }), uses)).toEqual({ count: 7, lastUsed: 700 });
    expect(usageOf(ext('missing'), uses)).toBeNull();
    expect(usageOf(ext('zero'), [use('zero', 0, 5)])).toBeNull();
    expect(pluginName('ops@market')).toBe('ops');
  });

  it('builds a usage map keyed by id', () => {
    const items = [ext('a'), ext('b')];
    const map = usageMap(items, [use('a', 4, 10)]);
    expect(map.get(items[0].id)).toEqual({ count: 4, lastUsed: 10 });
    expect(map.has(items[1].id)).toBe(false);
  });
});

describe('extension filters and sorting', () => {
  const items = [ext('pdf', { description: 'PDF forms' }), ext('reviewer', { kind: 'agent', scope: 'project', owner: 'app' }), ext('figma', { scope: 'plugin', owner: 'figma@official', removable: false })];

  it('keeps text, kind and scope filters and adds unused', () => {
    expect(filterExtensions(items, 'forms', 'all', 'all').map((item) => item.name)).toEqual(['pdf']);
    expect(filterExtensions(items, '', 'agent', 'project').map((item) => item.name)).toEqual(['reviewer']);
    const map = usageMap(items, [use('figma:figma', 1, 1)]);
    expect(filterExtensions(items, '', 'all', 'all', map).map((item) => item.name)).toEqual(['pdf', 'reviewer']);
    expect(filterExtensions(items, '', 'skill', 'all', map).map((item) => item.name)).toEqual(['pdf']);
  });

  it('sorts by name, uses and last used with unused last', () => {
    const list = [ext('c'), ext('a'), ext('b'), ext('d')];
    const map = usageMap(list, [use('c', 5, 10), use('b', 9, 5), use('d', 5, 20)]);
    expect(sortExtensions(list, 'name', map).map((item) => item.name)).toEqual(['a', 'b', 'c', 'd']);
    expect(sortExtensions(list, 'uses', map).map((item) => item.name)).toEqual(['b', 'c', 'd', 'a']);
    expect(sortExtensions(list, 'lastUsed', map).map((item) => item.name)).toEqual(['d', 'c', 'b', 'a']);
    expect(sortExtensions(list, 'uses', null).map((item) => item.name)).toEqual(['a', 'b', 'c', 'd']);
    expect(list.map((item) => item.name)).toEqual(['c', 'a', 'b', 'd']);
  });
});

describe('extension groups', () => {
  const items = [
    ext('zeta', { scope: 'plugin', owner: 'zed@m', removable: false }),
    ext('alpha', { scope: 'plugin', owner: 'alp@m', removable: false }),
    ext('beta', { scope: 'plugin', owner: 'alp@m', removable: false }),
    ext('rev', { kind: 'agent', scope: 'project', owner: 'app' }),
    ext('pdf'),
  ];

  it('puts user, then project, then plugin groups with totals', () => {
    const map = usageMap(items, [use('alp:alpha', 2, 50), use('beta', 3, 70), use('zed:zeta', 9, 10)]);
    const groups = groupExtensions(items, map);
    expect(groups.map((group) => group.label)).toEqual(['USER', 'app', 'alp', 'zed']);
    expect(groups[2]).toMatchObject({ scope: 'plugin', plugin: 'alp@m', uses: 5, lastUsed: 70 });
    expect(groups[2].items.map((item) => item.name)).toEqual(['alpha', 'beta']);
    expect(groups[0]).toMatchObject({ plugin: null, uses: 0, lastUsed: 0 });
    expect(groupExtensions(items, map, 'uses').map((group) => group.label)).toEqual(['USER', 'app', 'zed', 'alp']);
    expect(groupExtensions(items, map, 'lastUsed').map((group) => group.label)).toEqual(['USER', 'app', 'alp', 'zed']);
    expect(groupExtensions([], null)).toEqual([]);
  });

  it('collapses plugin groups only when there are many', () => {
    expect(collapsedByDefault({ scope: 'plugin' }, 4)).toBe(true);
    expect(collapsedByDefault({ scope: 'plugin' }, 3)).toBe(false);
    expect(collapsedByDefault({ scope: 'user' }, 10)).toBe(false);
  });

  it('lists visible rows and moves the selection', () => {
    const groups = groupExtensions(items, null);
    const rows = visibleRows(groups, (group) => group.scope === 'plugin');
    expect(rows.map(rowKey)).toEqual(['g:user:', `i:${items[4].id}`, 'g:project:app', `i:${items[3].id}`, 'g:plugin:alp@m', 'g:plugin:zed@m']);
    expect(moveSelection(rows, null, 1)).toBe('g:user:');
    expect(moveSelection(rows, null, -1)).toBe('g:plugin:zed@m');
    expect(moveSelection(rows, 'g:user:', 1)).toBe(`i:${items[4].id}`);
    expect(moveSelection(rows, 'g:user:', -1)).toBe('g:user:');
    expect(moveSelection(rows, 'g:plugin:zed@m', 1)).toBe('g:plugin:zed@m');
    expect(moveSelection(rows, 'gone', 1)).toBe('g:user:');
    expect(moveSelection([], null, 1)).toBeNull();
  });
});

describe('last used text', () => {
  const now = 100 * DAY;
  it('formats relative times', () => {
    expect(lastUsedText(null, now)).toBe('—');
    expect(lastUsedText(0, now)).toBe('—');
    expect(lastUsedText(now - 10_000, now)).toBe('just now');
    expect(lastUsedText(now + 10_000, now)).toBe('just now');
    expect(lastUsedText(now - 5 * 60_000, now)).toBe('5m ago');
    expect(lastUsedText(now - 3 * 3_600_000, now)).toBe('3h ago');
    expect(lastUsedText(now - 3 * DAY - 1000, now)).toBe('3d ago');
  });
});
