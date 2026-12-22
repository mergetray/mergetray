import { useCallback, useEffect, useLayoutEffect, useState, type RefObject } from "react";

import type { CodeFile } from "../bindings/CodeFile";
import type { StreamId } from "../bindings/StreamId";
import type { DiffItem } from "../lib/diffRows";
import { onHandEdit } from "../lib/handEdits";
import {
  handEdited,
  planTyping,
  typedAt,
  untouched,
  type HandEdits,
  type TypedRow,
  type TypingPlan,
} from "../lib/typedDiff";

/** A changed file shows up in the diff well within this. */
const RECENT_MS = 4000;
const CARD_MS = 360;
const EASE = "cubic-bezier(0.2, 0.8, 0.2, 1)";

const reducedMotion = () =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * The Code tab's files as someone edits them on the Design canvas: which to
 * type into, which just arrived, and which have nothing left and are leaving.
 * `list` names the list the files are from; another list starts over.
 */
export function useHandEdits(
  streamId: StreamId,
  list: string,
  files: readonly CodeFile[],
): HandEdits & { settled: (path: string) => void } {
  const [byHand, setByHand] = useState(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = onHandEdit((edited) => {
      if (edited !== streamId) return;
      setByHand(true);
      clearTimeout(timer);
      timer = setTimeout(() => {
        setByHand(false);
      }, RECENT_MS);
    });
    return () => {
      stop();
      clearTimeout(timer);
    };
  }, [streamId]);

  const fresh = (): HandEdits => ({ files, typed: new Map(), entering: new Set(), leaving: [] });
  const [state, setState] = useState(() => ({ list, edits: fresh() }));
  let edits = state.edits;
  if (state.list !== list) edits = fresh();
  else if (edits.files !== files) edits = handEdited(edits, files, byHand && !reducedMotion());
  if (edits !== state.edits) setState({ list, edits });

  const settled = useCallback((path: string) => {
    setState((current) => ({
      ...current,
      edits: {
        ...current.edits,
        entering: new Set([...current.edits.entering].filter((each) => each !== path)),
        leaving: current.edits.leaving.filter(({ file }) => file.path !== path),
      },
    }));
  }, []);
  return { ...edits, settled };
}

interface Typing {
  items: DiffItem[];
  turn: string;
  plan: TypingPlan | null;
  rows: TypedRow[] | null;
}

/**
 * A file's rows while an edit is typed into them, or null when they just
 * show. `edits` counts the edits to type; a file that's entering types its
 * first one, and one that's leaving goes back to what it was.
 */
export function useTypedRows(
  shown: DiffItem[],
  {
    edits,
    entering,
    leaving,
    still,
  }: { edits: number; entering: boolean; leaving: boolean; still: boolean },
): { rows: TypedRow[] | null; typing: boolean } {
  const turn = `${String(edits)}:${String(leaving)}`;
  const typing = (from: readonly DiffItem[] | readonly TypedRow[] | null): Typing => {
    const items = leaving ? untouched(shown) : shown;
    const plan = from === null || still ? null : planTyping(from, items);
    return { items: shown, turn, plan, rows: plan === null ? null : typedAt(plan, 0).rows };
  };
  const [first] = useState(() => typing(entering ? untouched(shown) : null));
  const [state, setState] = useState(first);
  let current = state;
  if (state.items !== shown || state.turn !== turn) {
    current = typing(state.turn === turn ? null : (state.rows ?? state.items));
    setState(current);
  }

  const { plan } = current;
  useEffect(() => {
    if (plan === null) return;
    const started = performance.now();
    let frame = 0;
    const step = (now: number) => {
      const { rows, done } = typedAt(plan, Math.max(0, now - started));
      setState((latest) => {
        if (latest.plan !== plan) return latest;
        if (!done) return { ...latest, rows };
        // One that's leaving has nothing else to show while it closes.
        return { ...latest, plan: null, rows: leaving ? rows : null };
      });
      if (!done) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [plan, leaving]);
  return { rows: current.rows, typing: plan !== null };
}

/** Opens a card that's entering, and closes one that's leaving once it has been typed out. */
export function useCardMotion(
  card: RefObject<HTMLElement | null>,
  motion: "in" | "out" | null,
  onEnd: () => void,
) {
  useLayoutEffect(() => {
    const element = card.current;
    if (element === null || motion === null) return;
    if (typeof element.animate !== "function") {
      onEnd();
      return;
    }
    const gap = getComputedStyle(element.parentElement ?? element).rowGap;
    const closed = {
      height: "0px",
      opacity: 0,
      marginBottom: gap === "normal" ? "0px" : `-${gap}`,
    };
    const open = { height: `${String(element.offsetHeight)}px`, opacity: 1, marginBottom: "0px" };
    const moving = element.animate(motion === "in" ? [closed, open] : [open, closed], {
      duration: CARD_MS,
      easing: EASE,
      fill: motion === "in" ? "none" : "forwards",
    });
    moving.onfinish = onEnd;
    return () => {
      moving.cancel();
    };
  }, [card, motion, onEnd]);
}
