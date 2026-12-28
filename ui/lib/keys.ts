const CODE_KEYS: Record<string, string> = { Slash: '/', Comma: ',', BracketLeft: '[', BracketRight: ']' };

export function shortcutKey(event: Pick<KeyboardEvent, 'key' | 'code'>): string {
  const letter = /^Key([A-Z])$/.exec(event.code);
  if (letter) return letter[1].toLowerCase();
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(event.code);
  if (digit) return digit[1];
  return CODE_KEYS[event.code] ?? event.key;
}

/** The key that goes with K and 1 to 6 on this computer. The handlers take Ctrl and ⌘ alike. */
export function modKey(userAgent: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): string {
  return /Mac/i.test(userAgent) ? '⌘' : 'Ctrl';
}
