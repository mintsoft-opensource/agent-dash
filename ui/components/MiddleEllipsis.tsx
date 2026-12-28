import { splitMiddle } from '@/lib/timeline';
import { cx } from './ui';

/** One line, in the mono, that cuts a long path in the middle, so both the start and the file name stay visible. */
export function MiddleEllipsis({ text, title = text, className }: { text: string; /** The tooltip, when it says more than the line. */ title?: string; className?: string }) {
  const [head, tail] = splitMiddle(text);
  if (!tail) return <span className={cx('block truncate font-mono', className)} title={title}>{text}</span>;
  return (
    <span className={cx('flex min-w-0 font-mono', className)} title={title}>
      <span className="truncate">{head}</span>
      <span className="shrink-0 whitespace-pre">{tail}</span>
    </span>
  );
}
