import type { Extension, ExtensionKind, ExtensionScope } from './types';

export type KindFilter = ExtensionKind | 'all';
export type ScopeFilter = ExtensionScope | 'all';

export function filterExtensions(items: Extension[], text: string, kind: KindFilter, scope: ScopeFilter): Extension[] {
  const needle = text.trim().toLowerCase();
  return items.filter(
    (item) =>
      (kind === 'all' || item.kind === kind) &&
      (scope === 'all' || item.scope === scope) &&
      (!needle || [item.name, item.description, item.owner].some((value) => value?.toLowerCase().includes(needle))),
  );
}

export function scopeLabel(item: Pick<Extension, 'scope' | 'owner'>): string {
  if (item.scope === 'user') return 'user';
  if (item.scope === 'project') return `project · ${item.owner}`;
  return `plugin · ${item.owner.split('@')[0]}`;
}

export function uninstallHint(owner: string): string {
  return `claude plugin uninstall ${owner}`;
}

export function counts(items: Extension[]): Record<ExtensionKind, number> {
  return { skill: items.filter((item) => item.kind === 'skill').length, agent: items.filter((item) => item.kind === 'agent').length };
}
