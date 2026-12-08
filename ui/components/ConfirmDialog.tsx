'use client';

import { useEffect, type ReactNode } from 'react';
import { Dialog, button } from './ui';

interface Props {
  title: string;
  confirm: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  children: ReactNode;
}

export function ConfirmDialog({ title, confirm, danger = false, onConfirm, onCancel, children }: Props) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onCancel();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onCancel]);

  return (
    <Dialog title={title} onClose={onCancel}>
      <div className="grid gap-2 text-sm text-soft [&_b]:font-semibold [&_b]:text-fg">{children}</div>
      <div className="mt-2 flex justify-end gap-2">
        <button className={button()} onClick={onCancel}>Cancel</button>
        <button className={button(danger ? 'danger' : 'warn')} autoFocus onClick={onConfirm}>{confirm}</button>
      </div>
    </Dialog>
  );
}
