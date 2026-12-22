import { useId, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

/**
 * A line of a card with its details in a tooltip, one per line, on hover and on keyboard focus. The
 * tooltip is drawn in the shell: the card clips what stands outside it.
 */
export function Tip({ lines, className, children }: { lines: string[]; className: string; children: ReactNode }) {
  const [at, setAt] = useState<{ host: Element; style: React.CSSProperties } | null>(null);
  const id = useId();
  const show = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const up = r.bottom > window.innerHeight / 2;
    setAt({
      host: el.closest('.sg-shell') ?? document.body,
      style: {
        left: Math.max(8, Math.min(r.left, window.innerWidth - 368)),
        ...(up ? { bottom: window.innerHeight - r.top + 4 } : { top: r.bottom + 4 }),
      },
    });
  };
  if (!lines.length) return <span className={className}>{children}</span>;
  return (
    <span
      className={className}
      tabIndex={0}
      // Empty: the card's own tooltip does not stand over this one
      title=""
      aria-describedby={at ? id : undefined}
      onPointerEnter={(e) => show(e.currentTarget)}
      onPointerLeave={() => setAt(null)}
      onPointerDown={() => setAt(null)}
      onFocus={(e) => show(e.currentTarget)}
      onBlur={() => setAt(null)}
      onKeyDown={(e) => {
        if (e.key === 'Escape') setAt(null);
      }}
    >
      {children}
      {at &&
        createPortal(
          <ul id={id} role="tooltip" className="sg-tip" style={at.style}>
            {lines.map((line, i) => (
              <li key={`${i}:${line}`}>{line}</li>
            ))}
          </ul>,
          at.host,
        )}
    </span>
  );
}
