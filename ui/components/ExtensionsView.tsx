'use client';

import { forwardRef, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { agentLabel, agentShort } from '@/lib/agents';
import { clockTime, shortPath } from '@/lib/format';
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
  usageMap,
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
import { Panel, Pill, button, caption, cx, fieldInput } from './ui';
import { AgentGlyph, Chevron, Icon } from './icons';

const KINDS: [KindFilter, string][] = [['all', 'ALL'], ['skill', 'SKILLS'], ['agent', 'AGENTS']];
const SCOPES: ScopeFilter[] = ['all', 'user', 'project', 'plugin'];
/** kind · name · scope tag · description · uses · last used · action */
const COLUMNS = 'grid grid-cols-[6ch_minmax(10ch,24ch)_9ch_minmax(0,1fr)_7ch_11ch_9ch] items-center gap-x-2 px-1.5 @max-[640px]:grid-cols-[6ch_minmax(0,1fr)_9ch_7ch_11ch_9ch]';
const HIDE_NARROW = '@max-[640px]:hidden';
const KIND_TEXT = { skill: 'text-phosphor', agent: 'text-ice' } as const;
const SMALL_BUTTON = 'px-2! py-0! text-[10px]! leading-[18px]';
const USES_HELP =
  'How often the model called each skill (Skill tool) or agent (Agent tool) in the last 30 days, read from transcripts. Skills you start yourself as slash commands are not recorded as tool calls, so "unused" means "not called by the model in 30 days".';
const SORTS: [ExtensionSort, string, string][] = [
  ['name', 'NAME', ''],
  ['uses', 'USES', USES_HELP],
  ['lastUsed', 'LAST USED', USES_HELP],
];

interface Props {
  link: AgentLink;
  /** Changes whenever the set of running project folders changes. */
  projects: string;
  /** Skill and agent calls of the last 30 days; null while the usage index is still being built. */
  uses: ExtensionUse[] | null;
  onToast: (toast: { ok: boolean; message: string }) => void;
  onCopy: (text: string, label: string) => void;
}

export const ExtensionsView = forwardRef<HTMLInputElement, Props>(function ExtensionsView({ link, projects, uses, onToast, onCopy }, filterRef) {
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
      if (event.metaKey || event.ctrlKey || event.altKey || document.querySelector('[role="dialog"]')) return;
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
      <Panel title="SKILLS & AGENTS" meta={meta} className="@container flex min-h-0 flex-col">
        <div className="mb-2 flex flex-wrap items-center gap-2">
          <input
            ref={filterRef}
            className={cx(fieldInput, 'min-w-[220px] flex-1')}
            placeholder="Filter by name, description or plugin ( / )"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            spellCheck={false}
          />
          <div className="flex items-center gap-1">
            <span className={caption}>KIND</span>
            {KINDS.map(([option, label]) => (
              <button key={option} className={button(kind === option ? 'on' : 'quiet')} aria-pressed={kind === option} onClick={() => setKind(option)}>{label}</button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className={cx(caption, 'ml-1')}>SCOPE</span>
            {SCOPES.map((option) => (
              <button key={option} className={button(scope === option ? 'on' : 'quiet')} aria-pressed={scope === option} onClick={() => setScope(option)}>{option.toUpperCase()}</button>
            ))}
          </div>
          {tools.length > 1 && (
            <div className="flex min-w-0 flex-wrap items-center gap-1">
              <span className={cx(caption, 'ml-1')}>TOOL</span>
              <button className={button(tool === null ? 'on' : 'quiet')} aria-pressed={tool === null} onClick={() => setAgent(null)}>ALL</button>
              {tools.map((item) => (
                <button
                  key={item.id}
                  className={cx(button(tool === item.id ? 'on' : 'quiet'), 'flex items-center gap-1 px-2')}
                  aria-pressed={tool === item.id}
                  title={`${agentLabel(item.id)} loads ${item.count}`}
                  onClick={() => setAgent(item.id)}
                >
                  <AgentGlyph agent={item.id} />
                  {agentShort(item.id).toUpperCase()}
                </button>
              ))}
            </div>
          )}
          <button
            className={button(unused ? 'on' : 'quiet')}
            aria-pressed={unused}
            disabled={uses === null}
            onClick={() => setUnused((value) => !value)}
            title={uses === null ? 'Usage is still being read from transcripts. This filter turns on when it is ready.' : `Only show entries with no recorded call in the last 30 days.\n${USES_HELP}`}
          >
            UNUSED 30D
          </button>
          <button className={button('quiet')} onClick={() => void load()} title="Reload" aria-label="Reload"><Icon name="refresh" size={13} /></button>
        </div>

        {error && items && (
          <p className="mb-2 flex items-center gap-2 text-red">
            <span className="min-w-0 truncate" title={error}>{error}</span>
            <button className={cx(button('quiet'), SMALL_BUTTON)} onClick={() => void load()}>RETRY</button>
          </p>
        )}

        <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]" role="list" aria-label="Skills and agents">
          <div className={cx(COLUMNS, 'sticky top-0 z-1 border-b border-line-strong bg-surface font-display text-[10px] leading-[24px] tracking-[0.2em] text-muted')}>
            <span>KIND</span>
            <SortHeader sort={sort} value="name" label="NAME" title="" onSort={setSort} />
            <span>SCOPE</span>
            <span className={HIDE_NARROW}>DESCRIPTION</span>
            {SORTS.slice(1).map(([value, label, title]) => (
              <SortHeader key={value} sort={sort} value={value} label={label} title={title} onSort={setSort} right />
            ))}
            <span />
          </div>

          {!items && !error && <p className="py-6 text-center text-muted">Loading skills and agents…</p>}
          {!items && error && (
            <div className="grid justify-items-center gap-2 py-6 text-center">
              <p className="text-red">Could not read skills and agents.</p>
              <p className="max-w-[70ch] text-[11px] break-all text-muted select-text">{error}</p>
              <button className={button('plain')} onClick={() => void load()}>RETRY</button>
            </div>
          )}
          {items && items.length === 0 && <p className="py-6 text-center text-muted">No skills or agents installed.</p>}
          {items && items.length > 0 && rows.length === 0 && (
            <div className="grid justify-items-center gap-2 py-6 text-center text-muted">
              <p>Nothing matches the filters.</p>
              <button className={cx(button('quiet'), SMALL_BUTTON)} onClick={clearFilters}>CLEAR FILTERS</button>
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
                    'flex w-full cursor-pointer items-center gap-2 border-b border-line px-1.5 text-left leading-[24px] hover:bg-phosphor/5',
                    selected === groupKey && 'bg-phosphor/10 outline outline-1 -outline-offset-1 outline-phosphor/40',
                  )}
                  onClick={() => {
                    setSelected(groupKey);
                    toggleGroup(group);
                  }}
                >
                  <Chevron open={open} className="w-[1.5ch] text-muted" />
                  <span className={cx(caption, 'shrink-0 tracking-[0.2em]')}>{group.scope.toUpperCase()}</span>
                  <span className="min-w-0 truncate font-display text-[11.5px] tracking-[0.08em]" title={group.plugin ?? group.label}>{group.label}</span>
                  <span className="shrink-0 text-[10.5px] text-muted">{group.items.length}</span>
                  <span className="ml-auto shrink-0 text-[10.5px] text-muted tabular-nums" title={USES_HELP}>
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
        <p className="mt-2 text-[10.5px] text-muted">
          Project items come from the folders of running sessions. Deleting moves the item into an <code>agent-dash-trash</code> folder next to it; a linked skill moves only its link, the shared copy stays. Restart a session to pick up changes. ↑/↓ select, Enter expands.
        </p>
      </Panel>

      <Panel title="TRASH" meta={`${trash.length} item${trash.length === 1 ? '' : 's'}`} className="max-h-[220px] overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">
        {trash.length === 0 ? (
          <p className="text-muted">Deleted skills and agents land here and can be restored.</p>
        ) : (
          <ol>
            {trash.map((item) => (
              <li key={item.id} className="grid grid-cols-[7ch_minmax(0,1fr)_auto] items-center gap-2 border-b border-line/50 py-1 text-[11px]">
                <span className={KIND_TEXT[item.kind]}>{item.kind}</span>
                <span className="truncate" title={item.restoreTo}>
                  {item.name} <span className="text-muted">· {item.owner} · deleted {clockTime(item.deletedAt)} · {shortPath(item.restoreTo)}</span>
                </span>
                <button className={button(item.restorable ? 'on' : 'quiet')} disabled={busy || !item.restorable} onClick={() => void restore(item)} title={item.restorable ? 'Move it back' : 'Something with this name is installed again'}>
                  RESTORE
                </button>
              </li>
            ))}
          </ol>
        )}
      </Panel>

      {pending && (
        <ConfirmDialog
          title={`DELETE ${pending.kind.toUpperCase()}`}
          confirm="DELETE"
          danger
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const item = pending;
            setPending(null);
            void remove(item);
          }}
        >
          <p>Remove <b>{pending.name}</b> ({scopeLabel(pending)}) from Claude Code?</p>
          {usedBy(pending).length > 1 && <p className="text-[11px] text-amber">{usedBy(pending).filter((id) => id !== 'claude').map(agentLabel).join(', ')} load{usedBy(pending).length === 2 ? 's' : ''} it from the same folder and lose{usedBy(pending).length === 2 ? 's' : ''} it too.</p>}
          <p className="text-[11px] break-all text-muted select-text">{pending.path}</p>
          {pending.linkTarget && <p className="text-[11px] text-muted">This is a link. Only the link moves; <span className="break-all">{pending.linkTarget}</span> stays.</p>}
          <p className="text-[11px] text-muted">It goes to the trash and can be restored.</p>
        </ConfirmDialog>
      )}
    </div>
  );
});

function SortHeader({ sort, value, label, title, right = false, onSort }: { sort: ExtensionSort; value: ExtensionSort; label: string; title: string; right?: boolean; onSort: (sort: ExtensionSort) => void }) {
  const active = sort === value;
  return (
    <button
      className={cx('cursor-pointer truncate tracking-[0.2em] hover:text-phosphor', right && 'text-right', active && 'text-phosphor')}
      aria-sort={active ? (value === 'name' ? 'ascending' : 'descending') : 'none'}
      title={title ? `${title}\nClick to sort.` : 'Click to sort.'}
      onClick={() => onSort(value)}
    >
      {label}
      {active && <span aria-hidden>{value === 'name' ? ' ↑' : ' ↓'}</span>}
    </button>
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
  const scopeTag = plugin ? 'PLUGIN' : item.scope === 'project' ? 'PROJECT' : 'USER';
  const tools = usedBy(item);
  const owned = ownerNote(item);
  const deleteButton = item.removable && (
    <button
      className={cx(button('crit'), SMALL_BUTTON, !expanded && 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100')}
      disabled={busy}
      onClick={(event) => {
        event.stopPropagation();
        onDelete();
      }}
      title={`Move ${item.name} to the trash`}
    >
      DELETE
    </button>
  );

  return (
    <div ref={rowRef} role="listitem" className={cx('group border-b border-phosphor/5 text-[11.5px]', (selected || expanded) && 'bg-phosphor/5', selected && 'outline outline-1 -outline-offset-1 outline-phosphor/40')}>
      <div className={cx(COLUMNS, 'h-[26px] cursor-pointer hover:bg-phosphor/5')} onClick={onToggle} aria-expanded={expanded}>
        <span className={KIND_TEXT[item.kind]}>{item.kind}</span>
        <span className="flex min-w-0 items-center gap-1.5" title={tools.length > 1 ? `${item.name}\nUsed by ${tools.map(agentLabel).join(', ')}` : item.name}>
          <span className="min-w-0 truncate">
            {item.name}
            {item.linkTarget && <span className="ml-1.5 text-[9px] tracking-[0.15em] text-muted">LINK</span>}
          </span>
          {tools.length > 1 && (
            <span className="flex shrink-0 items-center text-muted" aria-label={`Used by ${tools.map(agentLabel).join(', ')}`}>
              {tools.slice(0, 3).map((id) => <AgentGlyph key={id} agent={id} />)}
              {tools.length > 3 && <span className="text-[9.5px] tabular-nums">+{tools.length - 3}</span>}
            </span>
          )}
        </span>
        <span className="min-w-0">
          <Pill className="text-[9px]! tracking-[0.15em] text-muted" title={scopeLabel(item)}>{scopeTag}</Pill>
        </span>
        <span className={cx('min-w-0 truncate text-[10.5px] text-muted', HIDE_NARROW)} title={item.description ?? undefined}>{item.description ?? ''}</span>
        <span className={cx('text-right tabular-nums', found ? 'text-fg' : 'text-muted')}>{count}</span>
        <span className={cx('text-right tabular-nums', found ? 'text-fg' : 'text-muted')} title={found ? clockTime(found.lastUsed) : undefined}>{last}</span>
        <span className="flex justify-end">{!expanded && (deleteButton || (owned && <span className="truncate text-[9.5px] tracking-[0.1em] text-muted" title={owned}>{agentShort(item.agent).toUpperCase()}</span>))}</span>
      </div>
      {expanded && (
        <div className="grid gap-1.5 px-1.5 pt-1 pb-2.5 pl-[calc(6ch+1.25rem)] text-[11px]">
          {item.description && <p className="whitespace-pre-wrap text-fg/85 select-text">{item.description}</p>}
          <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-[10.5px]">
            <dt className={caption}>SCOPE</dt>
            <dd className="truncate" title={item.owner}>{scopeLabel(item)}</dd>
            <dt className={caption}>USED BY</dt>
            <dd className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-0.5">
              {tools.map((id) => (
                <span key={id} className="flex items-center gap-1">
                  <AgentGlyph agent={id} />
                  {agentLabel(id)}
                </span>
              ))}
            </dd>
            <dt className={caption}>PATH</dt>
            <dd className="truncate text-muted select-text" title={item.path}>{item.path}</dd>
            {item.linkTarget && (
              <>
                <dt className={caption}>LINKS TO</dt>
                <dd className="truncate text-muted select-text" title={item.linkTarget}>{item.linkTarget}</dd>
              </>
            )}
            <dt className={caption}>USES 30D</dt>
            <dd className="text-muted" title={USES_HELP}>
              {usage ? (found ? `${found.count} call${found.count === 1 ? '' : 's'}, last ${clockTime(found.lastUsed)}` : 'not called by the model in 30 days') : 'reading transcripts…'}
            </dd>
          </dl>
          <div className="flex flex-wrap items-center gap-2 pt-0.5">
            {deleteButton}
            {owned && <span className="text-[10.5px] text-muted">{owned}</span>}
            {plugin && (
              <>
                <button className={cx(button('quiet'), SMALL_BUTTON)} onClick={() => onCopy(uninstallHint(item.owner), 'Uninstall command')} title={uninstallHint(item.owner)}>
                  COPY UNINSTALL COMMAND
                </button>
                <span className="text-[10.5px] text-muted">Comes with the plugin {item.owner}; it is removed by uninstalling the plugin.</span>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
