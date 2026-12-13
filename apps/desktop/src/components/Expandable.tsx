import { useEffect, useRef, useState } from "react";
import { Prose } from "./Prose";
import { windowOf } from "../lib/realms";

/** Text that is cut off after a few lines, with a toggle to show the rest when it overflows. */
export function Expandable({ className, children }: { className?: string; children: string }) {
  const [open, setOpen] = useState(false);
  const [overflows, setOverflows] = useState(false);
  const textRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = textRef.current;
    if (node === null || open) return;
    const measure = () => {
      setOverflows(node.scrollHeight > node.clientHeight + 1);
    };
    measure();
    const observer = new (windowOf(node).ResizeObserver)(measure);
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [open, children]);
  return (
    <div className={className}>
      <div
        ref={textRef}
        className={
          open
            ? "expandable-text"
            : overflows
              ? "expandable-text expandable-clamped expandable-faded"
              : "expandable-text expandable-clamped"
        }
      >
        <Prose text={children} />
      </div>
      {overflows && (
        <button
          type="button"
          className="expandable-toggle"
          aria-expanded={open}
          onClick={() => {
            setOpen(!open);
          }}
        >
          {open ? "Show less" : "Read more"}
        </button>
      )}
    </div>
  );
}
