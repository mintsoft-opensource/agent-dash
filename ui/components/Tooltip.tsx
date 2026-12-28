'use client';

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { placeTip, type TipPlace } from '@/lib/tooltip';

/** How long the pointer rests on something before its tooltip opens. */
const DELAY_MS = 350;
/** Moving on to the next element within this time opens its tooltip at once. */
const GRACE_MS = 400;
const ATTRIBUTE = 'data-tip';

interface Tip {
  text: string;
  anchor: DOMRect;
}

/** The nearest element with a tooltip, taking its `title` over so the system tooltip does not open as well. */
function tipTarget(from: EventTarget | null): HTMLElement | null {
  if (!(from instanceof Element)) return null;
  const target = from.closest<HTMLElement>(`[title], [${ATTRIBUTE}]`);
  if (!target) return null;
  adopt(target);
  return target.getAttribute(ATTRIBUTE) ? target : null;
}

/**
 * Takes the `title` over and leaves an empty one, which keeps the system tooltip away. React does not know about it:
 * when it writes a new title that is taken over in turn, and when it removes the title the tooltip goes as well.
 */
function adopt(target: HTMLElement) {
  const title = target.getAttribute('title');
  if (title === null) target.removeAttribute(ATTRIBUTE);
  if (!title) return;
  target.setAttribute(ATTRIBUTE, title);
  target.setAttribute('title', '');
  // An icon-only control was named by its title alone: keep it named.
  if (!target.getAttribute('aria-label') && !target.textContent?.trim()) target.setAttribute('aria-label', title);
}

/**
 * One tooltip for the whole app. Elements keep writing a plain `title`; on hover or keyboard focus this layer shows
 * it as a card after a short delay instead of the system tooltip. Mount it once.
 */
export function TooltipLayer() {
  const [tip, setTip] = useState<Tip | null>(null);
  const [place, setPlace] = useState<TipPlace | null>(null);
  const card = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let current: HTMLElement | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let closedAt = 0;
    let watcher: MutationObserver | null = null;

    const close = () => {
      clearTimeout(timer);
      watcher?.disconnect();
      watcher = null;
      if (current) closedAt = Date.now();
      current = null;
      setTip(null);
    };
    const show = (target: HTMLElement) => {
      const text = target.getAttribute(ATTRIBUTE);
      if (!text || !target.isConnected) return close();
      setTip({ text, anchor: target.getBoundingClientRect() });
    };
    const open = (target: HTMLElement, wait: number) => {
      if (target === current) return;
      close();
      current = target;
      // A value that updates while the pointer rests on it writes `title` again: take it over again.
      watcher = new MutationObserver(() => {
        adopt(target);
        if (current === target) show(target);
      });
      watcher.observe(target, { attributes: true, attributeFilter: ['title'] });
      timer = setTimeout(() => current === target && show(target), wait);
    };

    const onOver = (event: PointerEvent) => {
      if (event.pointerType === 'touch') return;
      const target = tipTarget(event.target);
      if (!target) return close();
      open(target, Date.now() - closedAt < GRACE_MS ? 0 : DELAY_MS);
    };
    const onFocus = (event: FocusEvent) => {
      const target = tipTarget(event.target);
      // Only keyboard focus opens a tooltip; a click focuses too and has the pointer's tooltip already.
      if (target && target.matches(':focus-visible')) open(target, DELAY_MS);
    };
    const onLeave = (event: PointerEvent) => {
      if (event.relatedTarget === null) close();
    };

    document.addEventListener('pointerover', onOver);
    document.addEventListener('pointerout', onLeave);
    document.addEventListener('focusin', onFocus);
    document.addEventListener('focusout', close);
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', close);
    document.addEventListener('scroll', close, true);
    window.addEventListener('blur', close);
    return () => {
      close();
      document.removeEventListener('pointerover', onOver);
      document.removeEventListener('pointerout', onLeave);
      document.removeEventListener('focusin', onFocus);
      document.removeEventListener('focusout', close);
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', close);
      document.removeEventListener('scroll', close, true);
      window.removeEventListener('blur', close);
    };
  }, []);

  useLayoutEffect(() => {
    const node = card.current;
    if (!tip || !node) return setPlace(null);
    setPlace(placeTip(tip.anchor, { width: node.offsetWidth, height: node.offsetHeight }, { width: window.innerWidth, height: window.innerHeight }));
  }, [tip]);

  if (!tip) return null;
  return (
    <div
      ref={card}
      role="tooltip"
      className="pop pointer-events-none fixed z-70 max-w-[340px] rounded-sm px-2.5 py-1.5 text-xs leading-[17px] break-words whitespace-pre-line text-fg"
      style={place ? { left: place.left, top: place.top, opacity: 1 } : { left: 0, top: 0, opacity: 0 }}
    >
      {tip.text}
    </div>
  );
}
