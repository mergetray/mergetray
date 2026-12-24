import { useEffect, useRef, useState, type ReactNode } from "react";

import { advance, revealed, type Typing } from "../lib/typeOn";
import { Prose } from "./Prose";

/**
 * After a reply, how long the agent works in silence before dots show again. Longer
 * than a turn's end takes to be reported, so a last reply isn't followed by dots.
 */
const DOTS_DELAY_MS = 1600;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * An agent's bubble in a chat. It starts as typing dots, and the reply is typed
 * into the same bubble. What was written before it appeared shows at once.
 */
export function ChatReply({
  text,
  live,
  first,
  agent,
  children,
}: {
  /** The reply so far, or null while there's nothing to read yet. */
  text: string | null;
  /** Whether more of it may come. */
  live: boolean;
  /** Whether it's the turn's first reply, whose dots show straight away. */
  first: boolean;
  agent: string;
  /** Shown below the reply once it's all there. */
  children?: ReactNode;
}) {
  const [quiet, setQuiet] = useState(first);
  const waiting = text === null;
  useEffect(() => {
    if (!waiting || quiet) return;
    const timer = window.setTimeout(() => {
      setQuiet(true);
    }, DOTS_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting, quiet]);
  const shown = useTypeOn(text ?? "", !live);
  if (waiting && !quiet) return null;
  const dots = shown.text === "";
  return (
    <div className="message chat-reply" data-waiting={dots ? "" : undefined}>
      <span className="message-author">{agent}</span>
      {dots ? (
        <span className="chat-dots" role="status" aria-label={`${agent} is typing`}>
          <span />
          <span />
          <span />
        </span>
      ) : (
        <div className="chat-reply-text">
          <Prose text={shown.text} streaming={live} typed={shown.typed} />
          {shown.finished && children}
        </div>
      )}
    </div>
  );
}

function useTypeOn(text: string, complete: boolean) {
  // What's there when the bubble appears isn't news.
  const length = text.length;
  const typing = useRef<Typing>({ shown: length, speed: 0 });
  const [shown, setShown] = useState(length);
  // Text that was there first must not fade in again as more is typed after it.
  const [fresh] = useState(length === 0);
  const instant = reducedMotion();
  // Keep count, so the reply stays whole if motion is turned back on.
  if (instant && shown !== length) setShown(length);
  // One loop types until it catches up. Text can arrive on every frame, so more of
  // it only moves the target: restarting the loop each time would never type.
  const target = useRef(length);
  const frame = useRef<number | undefined>(undefined);
  useEffect(() => {
    target.current = length;
    if (instant) {
      if (frame.current !== undefined) cancelAnimationFrame(frame.current);
      frame.current = undefined;
      typing.current = { shown: length, speed: 0 };
      return;
    }
    if (frame.current !== undefined || typing.current.shown >= length) return;
    let last: number | undefined;
    const step = (now: number) => {
      typing.current = advance(typing.current, target.current, now - (last ?? now));
      last = now;
      setShown(Math.floor(typing.current.shown));
      frame.current =
        typing.current.shown < target.current ? requestAnimationFrame(step) : undefined;
    };
    frame.current = requestAnimationFrame(step);
  }, [length, instant]);
  useEffect(
    () => () => {
      if (frame.current !== undefined) cancelAnimationFrame(frame.current);
      frame.current = undefined;
    },
    [],
  );
  const at = instant ? length : Math.min(shown, length);
  return {
    text: instant ? text : revealed(text, at, complete),
    typed: fresh && !instant,
    finished: complete && at >= length,
  };
}
