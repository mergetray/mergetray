import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { openDialog } from "../lib/keyboardTargets";
import { TextInput } from "./TextInput";
import { useCallback, useEffect, useRef, useState } from "react";
import { FIND_DEBOUNCE_MS, findSpans, isSearchable, type Segment } from "../lib/streamFind";
import { Button } from "./Button";

/** Finds rendered stream text without changing React's DOM. */
export function StreamFind() {
  const host = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<Range[]>([]);
  const [active, setActive] = useState(0);

  const close = useCallback(() => {
    setOpen(false);
    previousFocus.current?.focus({ preventScroll: true });
  }, []);

  useGlobalKeydown((event) => {
    if (event.defaultPrevented || openDialog()) return;
    if (open && event.key === "Escape") {
      event.preventDefault();
      close();
      return;
    }
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "f") {
      event.preventDefault();
      if (!open && document.activeElement instanceof HTMLElement)
        previousFocus.current = document.activeElement;
      setOpen(true);
      input.current?.select();
    }
  });

  useEffect(() => {
    if (open) input.current?.select();
  }, [open]);

  useEffect(() => {
    const root = host.current?.parentElement;
    if (!root || !open) return;
    const search = () => {
      const ranges: Range[] = [];
      if (isSearchable(query)) {
        const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        const nodes: Text[] = [];
        const segments: Segment[] = [];
        let text = "";
        let block: Element | null = null;
        while (walker.nextNode()) {
          const node = walker.currentNode;
          if (!(node instanceof Text) || !node.parentElement) continue;
          if (
            host.current?.contains(node) ||
            node.parentElement.closest(
              "input, textarea, select, script, style, .xterm, details:not([open]) > :not(summary)",
            )
          )
            continue;
          if (node.parentElement.getClientRects().length === 0) continue;
          const nextBlock = node.parentElement.closest(
            "p, pre, li, h1, h2, h3, div, button, dt, dd, th, td",
          );
          if (block !== nextBlock) text += "\n";
          block = nextBlock;
          nodes.push(node);
          segments.push({ start: text.length, end: text.length + node.length });
          text += node.data;
        }
        for (const span of findSpans(text, segments, query)) {
          const start = nodes[span.start];
          const end = nodes[span.end];
          if (start && end) {
            const range = document.createRange();
            range.setStart(start, span.startOffset);
            range.setEnd(end, span.endOffset);
            ranges.push(range);
          }
        }
      }
      setMatches(ranges);
      setActive((current) => Math.min(current, Math.max(0, ranges.length - 1)));
    };
    // Wait for a pause in typing or streamed output instead of searching on every change.
    let timer = window.setTimeout(search, FIND_DEBOUNCE_MS);
    const schedule = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(search, FIND_DEBOUNCE_MS);
    };
    const observer = new MutationObserver((records) => {
      if (records.some((record) => !host.current?.contains(record.target))) schedule();
    });
    observer.observe(root, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["open"],
    });
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
    };
  }, [open, query]);

  useEffect(() => {
    if (open) {
      CSS.highlights.set("stream-find", new Highlight(...matches));
      const current = matches[active];
      if (current) {
        CSS.highlights.set("stream-find-active", new Highlight(current));
        const element = current.startContainer.parentElement;
        element?.scrollIntoView({ block: "nearest", inline: "nearest" });
        for (
          let parent = element;
          parent && parent !== host.current?.parentElement;
          parent = parent.parentElement
        ) {
          if (!/(auto|scroll)/.test(getComputedStyle(parent).overflowY)) continue;
          parent.scrollBy({
            top:
              current.getBoundingClientRect().top -
              parent.getBoundingClientRect().top -
              parent.clientHeight / 2,
          });
          break;
        }
      } else CSS.highlights.delete("stream-find-active");
    }
    return () => {
      CSS.highlights.delete("stream-find");
      CSS.highlights.delete("stream-find-active");
    };
  }, [open, matches, active]);

  const move = (delta: number) => {
    if (matches.length > 0)
      setActive((current) => (current + delta + matches.length) % matches.length);
  };

  return (
    <div
      ref={host}
      className="stream-find"
      hidden={!open}
      role="search"
      aria-label="Find in stream"
    >
      <TextInput
        ref={input}
        size="standard"
        fill={false}
        label="Find in stream"
        placeholder="Find in stream"
        value={query}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            move(event.shiftKey ? -1 : 1);
          }
        }}
        onChange={(value) => {
          setQuery(value);
          setActive(0);
        }}
      />
      <span role="status">
        {query !== "" && !isSearchable(query)
          ? "Keep typing"
          : matches.length === 0
            ? "0 matches"
            : `${String(active + 1)} of ${String(matches.length)}`}
      </span>
      <Button
        variant="ghost"
        size="standard"
        disabled={matches.length === 0}
        onClick={() => {
          move(-1);
        }}
      >
        Previous
      </Button>
      <Button
        variant="ghost"
        size="standard"
        disabled={matches.length === 0}
        onClick={() => {
          move(1);
        }}
      >
        Next
      </Button>
      <Button variant="ghost" size="standard" onClick={close}>
        Close
      </Button>
    </div>
  );
}
