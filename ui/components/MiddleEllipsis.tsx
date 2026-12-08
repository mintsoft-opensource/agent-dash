import { splitMiddle } from '@/lib/timeline';
import { cx } from './ui';

/** One line, in the mono, that cuts a long path in the middle, so both the start and the file name stay visible. */
export function MiddleEllipsis({ text, className }: { text: string; className?: string }) {
  const [head, tail] = splitMiddle(text);
  if (!tail) return <span className={cx('block truncate font-mono', className)} title={text}>{text}</span>;
  return (
    <span className={cx('flex min-w-0 font-mono', className)} title={text}>
      <span className="truncate">{head}</span>
      <span className="shrink-0 whitespace-pre">{tail}</span>
    </span>
  );
}
