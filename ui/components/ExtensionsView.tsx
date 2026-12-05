'use client';

import { forwardRef, useCallback, useEffect, useMemo, useState } from 'react';
import { clockTime, shortPath } from '@/lib/format';
import { counts, filterExtensions, scopeLabel, uninstallHint, type KindFilter, type ScopeFilter } from '@/lib/extensions';
import type { AgentLink } from '@/lib/link';
import type { Extension, TrashItem } from '@/lib/types';
import { ConfirmDialog } from './ConfirmDialog';
import { Panel, button, caption, cx, fieldInput } from './ui';

const KINDS: KindFilter[] = ['all', 'skill', 'agent'];
const SCOPES: ScopeFilter[] = ['all', 'user', 'project', 'plugin'];
const CELL = 'px-1.5 py-1 align-top';

interface Props {
  link: AgentLink;
  /** Changes whenever the set of running project folders changes. */
  projects: string;
  onToast: (toast: { ok: boolean; message: string }) => void;
  onCopy: (text: string, label: string) => void;
}

export const ExtensionsView = forwardRef<HTMLInputElement, Props>(function ExtensionsView({ link, projects, onToast, onCopy }, filterRef) {
  const [items, setItems] = useState<Extension[] | null>(null);
  const [trash, setTrash] = useState<TrashItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState('');
  const [kind, setKind] = useState<KindFilter>('all');
  const [scope, setScope] = useState<ScopeFilter>('all');
  const [pending, setPending] = useState<Extension | null>(null);
  const [busy, setBusy] = useState(false);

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

  const rows = useMemo(() => filterExtensions(items ?? [], filter, kind, scope), [items, filter, kind, scope]);
  const total = useMemo(() => counts(items ?? []), [items]);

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

  return (
    <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)_auto] gap-3">
      <Panel
        title="SKILLS & AGENTS"
        meta={items ? `${total.skill} skills · ${total.agent} agents` : 'loading…'}
        className="@container flex min-h-0 flex-col"
      >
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
            {KINDS.map((option) => (
              <button key={option} className={button(kind === option ? 'on' : 'quiet')} onClick={() => setKind(option)}>{option.toUpperCase()}</button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className={cx(caption, 'ml-1')}>SCOPE</span>
            {SCOPES.map((option) => (
              <button key={option} className={button(scope === option ? 'on' : 'quiet')} onClick={() => setScope(option)}>{option.toUpperCase()}</button>
            ))}
          </div>
          <button className={button('quiet')} onClick={() => void load()} title="Reload">↻</button>
        </div>
        {error && <p className="mb-2 text-red">{error}</p>}
        <div className="min-h-0 flex-1 overflow-y-auto [scrollbar-width:thin]">
          <table className="w-full table-fixed border-collapse text-[11.5px]">
            <thead className="sticky top-0 z-1 bg-surface">
              <tr className="text-left font-display text-[10px] tracking-[0.2em] text-muted">
                <th className={cx(CELL, 'w-[7ch] border-b border-line-strong')}>KIND</th>
                <th className={cx(CELL, 'border-b border-line-strong')}>NAME</th>
                <th className={cx(CELL, 'w-[24ch] border-b border-line-strong @max-[640px]:hidden')}>SCOPE</th>
                <th className={cx(CELL, 'w-[13ch] border-b border-line-strong text-right')} />
              </tr>
            </thead>
            <tbody>
              {rows.map((item) => (
                <tr key={item.id} className="border-b border-phosphor/5 hover:bg-phosphor/5">
                  <td className={cx(CELL, item.kind === 'skill' ? 'text-phosphor' : 'text-ice')}>{item.kind}</td>
                  <td className={CELL} title={item.linkTarget ? `${item.path}\n→ ${item.linkTarget}` : item.path}>
                    <span>{item.name}</span>
                    {item.linkTarget && <span className="ml-2 rounded border border-line px-1 text-[9px] tracking-[0.15em] text-muted">LINK</span>}
                    {item.description && <p className="line-clamp-2 text-[10.5px] text-muted">{item.description}</p>}
                  </td>
                  <td className={cx(CELL, 'truncate text-muted @max-[640px]:hidden')} title={item.owner}>{scopeLabel(item)}</td>
                  <td className={cx(CELL, 'text-right')}>
                    {item.removable ? (
                      <button className={button('crit')} disabled={busy} onClick={() => setPending(item)}>DELETE</button>
                    ) : (
                      <button className={button('quiet')} onClick={() => onCopy(uninstallHint(item.owner), 'Uninstall command')} title={`Comes with a plugin. Copy: ${uninstallHint(item.owner)}`}>
                        PLUGIN
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {items && rows.length === 0 && <p className="py-6 text-center text-muted">{items.length === 0 ? 'No skills or agents installed.' : 'Nothing matches the filter.'}</p>}
        </div>
        <p className="mt-2 text-[10.5px] text-muted">
          Project items come from the folders of running sessions. Deleting moves the item into an <code>agent-gui-trash</code> folder next to it; a linked skill moves only its link, the shared copy stays. Restart a session to pick up changes.
        </p>
      </Panel>

      <Panel title="TRASH" meta={`${trash.length} item${trash.length === 1 ? '' : 's'}`} className="max-h-[220px] overflow-y-auto [scrollbar-width:thin]">
        {trash.length === 0 ? (
          <p className="text-muted">Deleted skills and agents land here and can be restored.</p>
        ) : (
          <ol>
            {trash.map((item) => (
              <li key={item.id} className="grid grid-cols-[7ch_minmax(0,1fr)_auto] items-center gap-2 border-b border-line/50 py-1 text-[11px]">
                <span className={item.kind === 'skill' ? 'text-phosphor' : 'text-ice'}>{item.kind}</span>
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
          <p className="text-[11px] break-all text-muted select-text">{pending.path}</p>
          {pending.linkTarget && <p className="text-[11px] text-muted">This is a link. Only the link moves; <span className="break-all">{pending.linkTarget}</span> stays.</p>}
          <p className="text-[11px] text-muted">It goes to the trash and can be restored.</p>
        </ConfirmDialog>
      )}
    </div>
  );
});
