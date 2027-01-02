'use client';

import { forwardRef, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { agentLabel, agentShort } from '@/lib/agents';
import { clockTime, sentence, shortPath } from '@/lib/format';
import {
  collapsedByDefault,
  counts,
  extensionAgents,
  filterExtensions,
  groupExtensions,
  lastUsedText,
  moveSelection,
  ownerNote,
  rowKey,
  scopeLabel,
  sortExtensions,
  uninstallHint,
  usageMap, usesText,
  usedBy,
  visibleRows,
  type ExtensionGroup,
  type ExtensionSort,
  type ExtensionUse,
  type KindFilter,
  type ScopeFilter,
} from '@/lib/extensions';
import type { AgentLink } from '@/lib/link';
import type { Extension, TrashItem } from '@/lib/types';
import { ConfirmDialog } from './ConfirmDialog';
import { Panel, Pill, Segmented, SkeletonRows, button, caption, cx, dataHead, fieldInput, iconButton } from './ui';
import { AgentGlyph, Chevron, Icon } from './icons';

const KINDS: [KindFilter, string][] = [['all', 'All'], ['skill', 'Skills'], ['agent', 'Agents']];
const SCOPES: ScopeFilter[] = ['all', 'user', 'project', 'plugin'];
/** kind · name · scope tag · description · uses · last used · action */
const COLUMNS = 'grid grid-cols-[44px_minmax(96px,230px)_72px_minmax(0,1fr)_52px_92px_72px] items-center gap-x-2.5 px-1.5 @max-[640px]:grid-cols-[44px_minmax(0,1fr)_72px_52px_92px_72px]';
const HIDE_NARROW = '@max-[640px]:hidden';
/** Blue is kept for what is selected, so the two kinds are told apart by a quiet tone and by ice. */
const KIND_TEXT = { skill: 'text-soft', agent: 'text-ice' } as const;
const USES_HELP =
  'How often each skill or agent was used in the last 30 days: calls by the model, read from transcripts, plus skills you typed as slash commands, read from the prompt history. A built-in command with the same name as a skill cannot be told apart and is counted too.';
const SORTS: [ExtensionSort, string, string][] = [
  ['name', 'Name', ''],
  ['uses', 'Uses', USES_HELP],
  ['lastUsed', 'Last used', USES_HELP],
];

interface Props {
  link: AgentLink;
  /** Changes whenever the set of running project folders changes. */
  projects: string;
  /** Skill and agent calls of the last 30 days; null while the usage index is still being built. */
  uses: ExtensionUse[] | null;
  /** Why the counts could not be read; null while they can. */
  usesError: string | null;
  onToast: (toast: { ok: boolean; message: string }) => void;
  onCopy: (text: string, label: string) => void;
}

export const ExtensionsView = forwardRef<HTMLInputElement, Props>(function ExtensionsView({ link, projects, uses, usesError, onToast, onCopy }, filterRef) {
  const [items, setItems] = useState<Extension[] | null>(null);
  const [trash, setTrash] = useState<TrashItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState('');
  const [kind, setKind] = useState<KindFilter>('all');
  const [scope, setScope] = useState<ScopeFilter>('all');
  /** The tool chip that is on; null is every tool. */
  const [agent, setAgent] = useState<string | null>(null);
  const [unused, setUnused] = useState(false);
  const [sort, setSort] = useState<ExtensionSort>('name');
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [selected, setSelected] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [pending, setPending] = useState<Extension | null>(null);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const rowRefs = useRef(new Map<string, HTMLElement>());

  const load = useCallback(async () => {
    try {
      const [next, trashed] = await Promise.all([link.extensions(), link.trash()]);
      setItems(next);
      setTrash(trashed);
      setError(null);
    } catch (reason) {
      setError(String(reason));
    }
  }, [link]);

  useEffect(() => {
    void load();
  }, [load, projects]);

  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);

  useEffect(() => {
    if (uses === null) setUnused(false);
  }, [uses]);

  const usage = useMemo(() => (uses ? usageMap(items ?? [], uses) : null), [items, uses]);
  const tools = useMemo(() => extensionAgents(items ?? []), [items]);
  // A chosen tool that no longer loads anything falls back to every tool.
  const tool = agent !== null && tools.some((item) => item.id === agent) ? agent : null;
  const rows = useMemo(() => filterExtensions(items ?? [], filter, kind, scope, unused ? usage : null, tool), [items, filter, kind, scope, unused, usage, tool]);
  const groups = useMemo(() => groupExtensions(sortExtensions(rows, sort, usage), usage, sort), [rows, sort, usage]);
  const pluginGroups = groups.filter((group) => group.scope === 'plugin').length;
  const isCollapsed = useCallback(
    (group: ExtensionGroup) => collapsed[group.key] ?? (filter.trim() ? false : collapsedByDefault(group, pluginGroups)),
    [collapsed, filter, pluginGroups],
  );
  const visible = useMemo(() => visibleRows(groups, isCollapsed), [groups, isCollapsed]);
  const shown = useMemo(() => counts(rows), [rows]);
  const total = useMemo(() => counts(items ?? []), [items]);
  const filtered = rows.length !== (items?.length ?? 0);

  const toggleGroup = useCallback((group: ExtensionGroup) => setCollapsed((state) => ({ ...state, [group.key]: !isCollapsed(group) })), [isCollapsed]);
  const toggleItem = useCallback((item: Extension) => setExpanded((current) => (current === item.id ? null : item.id)), []);

  const activate = useCallback(
    (key: string) => {
      setSelected(key);
      if (key.startsWith('g:')) {
        const group = groups.find((candidate) => `g:${candidate.key}` === key);
        if (group) toggleGroup(group);
      } else {
        setExpanded((current) => (current === key.slice(2) ? null : key.slice(2)));
      }
    },
    [groups, toggleGroup],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || document.querySelector('[role="dialog"]')) return;
      const target = event.target instanceof HTMLElement ? event.target : null;
      if (target?.closest('input, textarea, select')) return;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        setSelected((current) => moveSelection(visible, current, event.key === 'ArrowDown' ? 1 : -1));
      } else if (event.key === 'Enter' && selected && !target?.closest('button, a')) {
        event.preventDefault();
        activate(selected);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [visible, selected, activate]);

  useEffect(() => {
    if (selected) rowRefs.current.get(selected)?.scrollIntoView({ block: 'nearest' });
  }, [selected]);

  const remove = useCallback(
    async (item: Extension) => {
      setBusy(true);
      try {
        await link.removeExtension(item.id);
        onToast({ ok: true, message: `Moved ${item.kind} "${item.name}" to the trash. Restore it below.` });
      } catch (reason) {
        onToast({ ok: false, message: String(reason) });
      }
      setBusy(false);
      await load();
    },
    [link, load, onToast],
  );

  const restore = useCallback(
    async (item: TrashItem) => {
      setBusy(true);
      try {
        await link.restoreExtension(item.id);
        onToast({ ok: true, message: `Restored ${item.kind} "${item.name}".` });
      } catch (reason) {
        onToast({ ok: false, message: String(reason) });
      }
      setBusy(false);
      await load();
    },
    [link, load, onToast],
  );

  const clearFilters = () => {
    setFilter('');
    setKind('all');
    setScope('all');
    setAgent(null);
    setUnused(false);
  };

  const register = (key: string) => (element: HTMLElement | null) => {
    if (element) rowRefs.current.set(key, element);
    else rowRefs.current.delete(key);
  };

  const meta = !items
    ? error
      ? 'unavailable'
      : 'loading…'
    : filtered
      ? `${shown.skill} of ${total.skill} skills · ${shown.agent} of ${total.agent} agents`
      : `${total.skill} skills · ${total.agent} agents`;

  return (
    <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)_auto] gap-3">
      <Panel title="Skills & agents" meta={meta} className="@container flex min-h-0 flex-col">
        <div className="mb-3 flex flex-wrap items-center gap-x-3 gap-y-2">
          <input
            ref={filterRef}
            className={cx(fieldInput, 'min-w-[220px] flex-1')}
            aria-label="Filter skills and agents"
            placeholder="Filter by name, description or plugin ( / )"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            spellCheck={false}
          />
          <div className="flex items-center gap-2">
            <span className={caption}>Kind</span>
            <Segmented label="Kind" items={KINDS.map(([value, label]) => ({ value, label }))} value={kind} onChange={setKind} />
          </div>
          <div className="flex items-center gap-2">
            <span className={caption}>Scope</span>
            <Segmented label="Scope" items={SCOPES.map((value) => ({ value, label: sentence(value) }))} value={scope} onChange={setScope} />
          </div>
          {tools.length > 1 && (
            <div className="flex min-w-0 items-center gap-2">
              <span className={caption}>CLI</span>
              <Segmented
                label="Loaded by"
                wrap
                value={tool}
                onChange={setAgent}
                items={[
                  { value: null as string | null, label: 'All' },
                  ...tools.map((item) => ({
                    value: item.id as string | null,
                    title: `${agentLabel(item.id)} loads ${item.count}`,
                    label: (
                      <>
                        <AgentGlyph agent={item.id} />
                        {agentShort(item.id)}
                      </>
                    ),
                  })),
                ]}
              />
            </div>
          )}
          <button
            className={button(unused ? 'primary' : 'secondary')}
            aria-pressed={unused}
            disabled={uses === null}
            onClick={() => setUnused((value) => !value)}
            title={uses === null ? usesError ? `Usage could not be read: ${usesError}` : 'Usage is still being read from transcripts. This filter turns on when it is ready.' : `Only show entries with no recorded use in the last 30 days.\n${USES_HELP}`}
          >
            Unused 30d
          </button>
          <button className={iconButton} onClick={() => void load()} title="Reload" aria-label="Reload"><Icon name="refresh" size={14} /></button>
        </div>

        {usesError && uses === null && <p className="mb-2 truncate text-xs text-red" role="alert" title={usesError}>Usage could not be read: {usesError}</p>}
        {error && items && (
          <p className="mb-2 flex items-center gap-2 text-xs text-red">
            <span className="min-w-0 truncate" title={error}>{error}</span>
            <button className={button('secondary', 'sm')} onClick={() => void load()}>Retry</button>
          </p>
        )}

        <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]" role="list" aria-label="Skills and agents">
          <div className={cx(COLUMNS, dataHead, 'sticky top-0 z-1 bg-panel leading-[26px]')}>
            <span>Kind</span>
            <SortHeader sort={sort} value="name" label="Name" title="" onSort={setSort} />
            <span>Scope</span>
            <span className={HIDE_NARROW}>Description</span>
            {SORTS.slice(1).map(([value, label, title]) => (
              <SortHeader key={value} sort={sort} value={value} label={label} title={title} onSort={setSort} right />
            ))}
            <span />
          </div>

          {!items && !error && <SkeletonRows rows={8} label="Loading skills and agents" className="px-1.5 pt-3" />}
          {!items && error && (
            <div className="grid justify-items-center gap-2 py-8 text-center">
              <p className="text-sm font-medium text-red">Could not read skills and agents.</p>
              <p className="max-w-[70ch] font-mono text-xs break-all text-muted select-text">{error}</p>
              <button className={button('secondary')} onClick={() => void load()}>Retry</button>
            </div>
          )}
          {items && items.length === 0 && <p className="py-8 text-center text-sm text-muted">No skills or agents installed.</p>}
          {items && items.length > 0 && rows.length === 0 && (
            <div className="grid justify-items-center gap-2 py-8 text-center text-sm text-muted">
              <p>Nothing matches the filters.</p>
              <button className={button('secondary', 'sm')} onClick={clearFilters}>Clear filters</button>
            </div>
          )}

          {groups.map((group) => {
            const open = !isCollapsed(group);
            const groupKey = `g:${group.key}`;
            return (
              <div key={group.key} role="group" aria-label={group.label}>
                <button
                  ref={register(groupKey)}
                  tabIndex={-1}
                  aria-expanded={open}
                  className={cx(
                    'mt-1 flex w-full cursor-pointer items-center gap-2 rounded-sm bg-fg/4 px-1.5 text-left leading-[26px] transition-colors duration-150 hover:bg-fg/8',
                    selected === groupKey && 'bg-phosphor/10 inset-ring inset-ring-phosphor/35 hover:bg-phosphor/14',
                  )}
                  onClick={() => {
                    setSelected(groupKey);
                    toggleGroup(group);
                  }}
                >
                  <Chevron open={open} className="w-[1.5ch] text-muted" />
                  {group.scope !== 'user' && <span className={cx(caption, 'shrink-0')}>{group.scope}</span>}
                  <span className="min-w-0 truncate text-xs font-medium" title={group.plugin ?? group.label}>{group.label}</span>
                  <span className="num shrink-0 text-2xs text-muted">{group.items.length}</span>
                  <span className="ml-auto shrink-0 text-2xs text-muted tabular-nums" title={USES_HELP}>
                    {usage ? `${group.uses} use${group.uses === 1 ? '' : 's'}` : '…'}
                  </span>
                </button>
                {open &&
                  group.items.map((item) => (
                    <Row
                      key={item.id}
                      item={item}
                      usage={usage}
                      now={now}
                      busy={busy}
                      selected={selected === `i:${item.id}`}
                      expanded={expanded === item.id}
                      rowRef={register(rowKey({ type: 'item', id: item.id }))}
                      onToggle={() => {
                        setSelected(`i:${item.id}`);
                        toggleItem(item);
                      }}
                      onDelete={() => setPending(item)}
                      onCopy={onCopy}
                    />
                  ))}
              </div>
            );
          })}
        </div>
        <p className="mt-2 text-2xs text-muted">
          Project items come from the folders of running sessions. Deleting moves the item into an <code>agent-dash-trash</code> folder next to it; a linked skill moves only its link, the shared copy stays. Restart a session to pick up changes. ↑ ↓ select, Enter expands.
        </p>
      </Panel>

      <Panel title="Trash" meta={`${trash.length} item${trash.length === 1 ? '' : 's'}`} className="max-h-[220px] overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
        {trash.length === 0 ? (
          <p className="text-xs text-muted">Deleted skills and agents land here and can be restored.</p>
        ) : (
          <ol>
            {trash.map((item) => (
              <li key={item.id} className="grid grid-cols-[7ch_minmax(0,1fr)_auto] items-center gap-2 border-b border-line py-1.5 text-xs last:border-b-0">
                <span className={KIND_TEXT[item.kind]}>{item.kind}</span>
                <span className="truncate" title={item.restoreTo}>
                  <span className="font-medium">{item.name}</span> <span className="text-muted tabular-nums">· {item.owner} · deleted {clockTime(item.deletedAt)} · <span className="font-mono text-2xs">{shortPath(item.restoreTo)}</span></span>
                </span>
                <button className={button('secondary', 'sm')} disabled={busy || !item.restorable} onClick={() => void restore(item)} title={item.restorable ? 'Move it back' : 'Something with this name is installed again'}>
                  Restore
                </button>
              </li>
            ))}
          </ol>
        )}
      </Panel>

      {pending && (
        <ConfirmDialog
          title={`Delete ${pending.kind}`}
          confirm="Delete"
          danger
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const item = pending;
            setPending(null);
            void remove(item);
          }}
        >
          <p>Remove <b>{pending.name}</b> ({scopeLabel(pending)}) from Claude Code?</p>
          {usedBy(pending).length > 1 && <p className="text-xs text-amber">{usedBy(pending).filter((id) => id !== 'claude').map(agentLabel).join(', ')} load{usedBy(pending).length === 2 ? 's' : ''} it from the same folder and lose{usedBy(pending).length === 2 ? 's' : ''} it too.</p>}
          <p className="font-mono text-xs break-all text-muted select-text">{pending.path}</p>
          {pending.linkTarget && <p className="text-xs text-muted">This is a link. Only the link moves; <span className="break-all">{pending.linkTarget}</span> stays.</p>}
          <p className="text-xs text-muted">It goes to the trash and can be restored.</p>
        </ConfirmDialog>
      )}
    </div>
  );
});

function SortHeader({ sort, value, label, title, right = false, onSort }: { sort: ExtensionSort; value: ExtensionSort; label: string; title: string; right?: boolean; onSort: (sort: ExtensionSort) => void }) {
  const active = sort === value;
  return (
    // The list is a list, not a table, so the sort is told by the button itself: pressed, and named with its order.
    <span className={cx('flex min-w-0', right && 'justify-end')}>
      <button
        className={cx('min-w-0 cursor-pointer truncate [text-transform:var(--caps)] transition-colors duration-150 hover:text-fg', right && 'text-right', active && 'text-phosphor')}
        aria-pressed={active}
        aria-label={`Sort by ${label.toLowerCase()}${active ? (value === 'name' ? ', A to Z' : ', highest first') : ''}`}
        title={title ? `${title}\nClick to sort.` : 'Click to sort.'}
        onClick={() => onSort(value)}
      >
        {label}
        {active && <span aria-hidden>{value === 'name' ? ' ↑' : ' ↓'}</span>}
      </button>
    </span>
  );
}

interface RowProps {
  item: Extension;
  usage: ReturnType<typeof usageMap> | null;
  now: number;
  busy: boolean;
  selected: boolean;
  expanded: boolean;
  rowRef: (element: HTMLElement | null) => void;
  onToggle: () => void;
  onDelete: () => void;
  onCopy: (text: string, label: string) => void;
}

function Row({ item, usage, now, busy, selected, expanded, rowRef, onToggle, onDelete, onCopy }: RowProps) {
  const found = usage?.get(item.id) ?? null;
  const count = usage ? String(found?.count ?? 0) : '…';
  const last = usage ? lastUsedText(found?.lastUsed, now) : '…';
  const plugin = item.scope === 'plugin';
  const scopeTag = plugin ? 'Plugin' : item.scope === 'project' ? 'Project' : 'User';
  const tools = usedBy(item);
  const owned = ownerNote(item);
  const deleteButton = item.removable && (
    <button
      className={cx(button('danger', 'sm'), !expanded && 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100')}
      disabled={busy}
      onClick={(event) => {
        event.stopPropagation();
        onDelete();
      }}
      title={`Move ${item.name} to the trash`}
    >
      Delete
    </button>
  );

  return (
    <div ref={rowRef} role="listitem" className={cx('group rounded-sm border-b border-line text-xs', (selected || expanded) && 'bg-phosphor/6', selected && 'inset-ring inset-ring-phosphor/35')}>
      <div className={cx(COLUMNS, 'h-7 cursor-pointer rounded-sm transition-colors duration-150 hover:bg-fg/5')} onClick={onToggle}>
        <span className={cx('text-2xs', KIND_TEXT[item.kind])}>{item.kind}</span>
        <span className="flex min-w-0 items-center gap-1.5" title={tools.length > 1 ? `${item.name}\nUsed by ${tools.map(agentLabel).join(', ')}` : item.name}>
          {/* The click goes on to the row, which opens or closes. */}
          <button className="min-w-0 cursor-pointer truncate text-left font-medium" aria-expanded={expanded} tabIndex={selected ? 0 : -1}>
            {item.name}
            {item.linkTarget && <span className="ml-1.5 text-2xs font-normal text-muted">link</span>}
          </button>
          {tools.length > 1 && (
            <span className="flex shrink-0 items-center text-muted" aria-label={`Used by ${tools.map(agentLabel).join(', ')}`}>
              {tools.slice(0, 3).map((id) => <AgentGlyph key={id} agent={id} />)}
              {tools.length > 3 && <span className="text-2xs num">+{tools.length - 3}</span>}
            </span>
          )}
        </span>
        <span className="min-w-0">
          <Pill className="text-2xs! text-muted" title={scopeLabel(item)}>{scopeTag}</Pill>
        </span>
        <span className={cx('min-w-0 truncate text-2xs text-muted', HIDE_NARROW)} title={item.description ?? undefined}>{item.description ?? ''}</span>
        <span className={cx('text-right num', found ? 'text-fg' : 'text-muted')}>{count}</span>
        <span className={cx('text-right num', found ? 'text-fg' : 'text-muted')} title={found ? clockTime(found.lastUsed) : undefined}>{last}</span>
        <span className="flex justify-end">{!expanded && (deleteButton || (owned && <span className="truncate text-2xs text-muted" title={owned}>read-only</span>))}</span>
      </div>
      {expanded && (
        <div className="grid gap-2 px-1.5 pt-1 pb-3 pl-[60px] text-xs">
          {item.description && <p className="max-w-[90ch] text-sm whitespace-pre-wrap text-soft select-text">{item.description}</p>}
          <dl className="grid grid-cols-[auto_minmax(0,1fr)] items-baseline gap-x-3 gap-y-1 text-xs">
            <dt className={caption}>Scope</dt>
            <dd className="truncate" title={item.owner}>{scopeLabel(item)}</dd>
            <dt className={caption}>Used by</dt>
            <dd className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-0.5">
              {tools.map((id) => (
                <span key={id} className="flex items-center gap-1">
                  <AgentGlyph agent={id} />
                  {agentLabel(id)}
                </span>
              ))}
            </dd>
            <dt className={caption}>Path</dt>
            <dd className="truncate font-mono text-2xs text-muted select-text" title={item.path}>{item.path}</dd>
            {item.linkTarget && (
              <>
                <dt className={caption}>Links to</dt>
                <dd className="truncate font-mono text-2xs text-muted select-text" title={item.linkTarget}>{item.linkTarget}</dd>
              </>
            )}
            <dt className={caption}>Uses 30d</dt>
            <dd className="text-muted tabular-nums" title={USES_HELP}>
              {usage ? (found ? `${usesText(found)}, last ${clockTime(found.lastUsed)}` : 'Not used in 30 days') : 'Reading transcripts…'}
            </dd>
          </dl>
          <div className="flex flex-wrap items-center gap-2 pt-0.5">
            {deleteButton}
            {owned && <span className="text-2xs text-muted">{owned}</span>}
            {plugin && (
              <>
                <button className={button('secondary', 'sm')} onClick={() => onCopy(uninstallHint(item.owner), 'Uninstall command')} title={uninstallHint(item.owner)}>
                  Copy uninstall command
                </button>
                <span className="text-2xs text-muted">Comes with the plugin {item.owner}; it is removed by uninstalling the plugin.</span>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
