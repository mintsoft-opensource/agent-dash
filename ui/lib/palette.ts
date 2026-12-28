/** One entry of the command palette. `run` is called after the palette closed. */
export interface Command {
  id: string;
  group: string;
  label: string;
  /** Shown on the right: a shortcut or a short note. */
  hint?: string;
  /** The hint is something to act on: a session that needs input. */
  urgent?: boolean;
  /** Extra words the entry can be found by. */
  keywords?: string;
  run: () => void;
}

function score(command: Pick<Command, 'label' | 'keywords' | 'group'>, words: string[]): number {
  const label = command.label.toLowerCase();
  const rest = `${command.group} ${command.keywords ?? ''}`.toLowerCase();
  let total = 0;
  for (const word of words) {
    if (label.startsWith(word)) total += 4;
    else if (label.split(/[^\p{L}\p{N}]+/u).some((part) => part.startsWith(word))) total += 3;
    else if (label.includes(word)) total += 2;
    else if (rest.includes(word)) total += 1;
    else return -1;
  }
  return total;
}

/** Every word of the query must be found in the label, the group or the keywords; better matches come first, ties keep their order. */
export function filterCommands<T extends Pick<Command, 'label' | 'keywords' | 'group'>>(commands: T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return commands;
  return commands
    .map((command, index) => ({ command, index, value: score(command, words) }))
    .filter((item) => item.value >= 0)
    .sort((a, b) => b.value - a.value || a.index - b.index)
    .map((item) => item.command);
}

/** Moves the highlighted row and wraps around. */
export function step(index: number, delta: number, count: number): number {
  return count === 0 ? 0 : (((index + delta) % count) + count) % count;
}
