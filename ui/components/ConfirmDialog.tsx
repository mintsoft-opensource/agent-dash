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
      {children}
      <div className="mt-1.5 flex justify-end gap-2">
        <button className={button()} onClick={onCancel}>CANCEL</button>
        <button className={button(danger ? 'crit' : 'warn')} autoFocus onClick={onConfirm}>{confirm}</button>
      </div>
    </Dialog>
  );
}
