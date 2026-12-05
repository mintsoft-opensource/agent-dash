'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { cx } from './ui';

export interface ToastInput {
  ok: boolean;
  message: string;
}

interface Toast extends ToastInput {
  id: number;
}

const LIFETIME_MS = 4500;
const MAX_SHOWN = 4;

/** One queue for every message of the app: newest at the bottom, each leaves on its own or on a click. */
export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const next = useRef(1);
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>());

  const dismiss = useCallback((id: number) => {
    clearTimeout(timers.current.get(id));
    timers.current.delete(id);
    setToasts((list) => list.filter((toast) => toast.id !== id));
  }, []);

  const push = useCallback(
    (toast: ToastInput) => {
      const id = next.current++;
      setToasts((list) => [...list.filter((item) => item.message !== toast.message), { ...toast, id }].slice(-MAX_SHOWN));
      timers.current.set(id, setTimeout(() => dismiss(id), toast.ok ? LIFETIME_MS : LIFETIME_MS * 2));
    },
    [dismiss],
  );

  useEffect(() => {
    const pending = timers.current;
    return () => pending.forEach((timer) => clearTimeout(timer));
  }, []);

  return { toasts, push, dismiss };
}

export function Toasts({ toasts, onDismiss }: { toasts: Toast[]; onDismiss: (id: number) => void }) {
  return (
    <div className="fixed right-[18px] bottom-[34px] z-70 grid max-w-[min(520px,calc(100vw-36px))] gap-1.5" aria-live="polite">
      {toasts.map((toast) => (
        <button
          key={toast.id}
          role={toast.ok ? 'status' : 'alert'}
          className={cx('cursor-pointer rounded-md border bg-surface px-3.5 py-2.5 text-left break-words shadow-lg select-text', toast.ok ? 'border-work/70 text-fg' : 'border-red text-red')}
          onClick={() => onDismiss(toast.id)}
          title="Dismiss"
        >
          {toast.message}
        </button>
      ))}
    </div>
  );
}
