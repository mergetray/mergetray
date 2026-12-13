import { useCallback, useEffect, useRef, useState } from "react";
import type { StreamCode } from "../bindings/StreamCode";

export interface FindingTarget {
  id: string;
}

/** Existing findings respect saved folds. Only newly observed agent findings open files. */
export function useFindingNavigation(
  code: StreamCode | null,
  focus: FindingTarget | null,
  rendered: StreamCode | null,
  showBranch: () => void,
) {
  const [seen, setSeen] = useState<ReadonlySet<string> | null>(null);
  const [opened, setOpened] = useState<ReadonlyMap<string, FindingTarget>>(new Map());
  const [following, setFollowing] = useState(focus === null);
  const [latest, setLatest] = useState<FindingTarget | null>(null);
  const [target, setTarget] = useState<FindingTarget | null>(focus);
  const [requested, setRequested] = useState(focus);
  if (focus !== requested) {
    setRequested(focus);
    setTarget(focus);
    setFollowing(false);
  }
  if (code !== null) {
    const comments = [...code.files.flatMap((file) => file.comments), ...code.unlistedComments];
    if (latest !== null && !comments.some((comment) => comment.id === latest.id)) setLatest(null);
    const arrived = comments.filter((comment) => !seen?.has(comment.id));
    if (seen === null || arrived.length > 0) {
      setSeen(new Set(comments.map((comment) => comment.id)));
      if (seen !== null) {
        const findings = arrived.filter(
          (comment) => comment.author.type === "agent" && comment.status === "open",
        );
        if (findings.length > 0) {
          setOpened((current) => {
            const next = new Map(current);
            for (const comment of findings) next.set(comment.path, { id: comment.id });
            return next;
          });
          const newest = findings.sort((a, b) => a.createdAt - b.createdAt).at(-1);
          if (newest) {
            const next = { id: newest.id };
            setLatest(next);
            if (following && focus === requested) setTarget(next);
          }
        }
      }
    }
  }
  const collapse = useCallback(
    (path: string) => {
      setOpened((current) => {
        const next = new Map(current);
        next.delete(path);
        return next;
      });
      setTarget((current) =>
        code?.files.some(
          (file) =>
            file.path === path && file.comments.some((comment) => comment.id === current?.id),
        )
          ? null
          : current,
      );
    },
    [code],
  );
  const shown = useRef<FindingTarget | null>(null);
  useEffect(() => {
    if (target === null || shown.current === target) return;
    showBranch();
  }, [target, showBranch]);
  const root = useRef<HTMLDivElement>(null);
  const scrollTop = useRef(0);
  useEffect(() => {
    const scroller = root.current?.closest<HTMLElement>(".stream-tab-scroll");
    if (!scroller) return;
    scrollTop.current = scroller.scrollTop;
    const scroll = () => {
      if (scroller.scrollTop < scrollTop.current) setFollowing(false);
      scrollTop.current = scroller.scrollTop;
    };
    scroller.addEventListener("scroll", scroll, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", scroll);
    };
  }, [rendered]);
  useEffect(() => {
    if (target === null || rendered === null || shown.current === target) return;
    const frame = requestAnimationFrame(() => {
      const thread = root.current?.querySelector<HTMLElement>(
        `[data-comment-id="${CSS.escape(target.id)}"]`,
      );
      if (thread) {
        shown.current = target;
        thread.scrollIntoView({ block: "center" });
        scrollTop.current =
          root.current?.closest<HTMLElement>(".stream-tab-scroll")?.scrollTop ?? 0;
        thread.focus({ preventScroll: true });
      }
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [target, rendered]);
  return {
    root,
    target,
    opened,
    collapse,
    following,
    latest,
    stop: () => {
      setFollowing(false);
    },
    resume: () => {
      setFollowing(true);
      if (latest) setTarget({ ...latest });
    },
  };
}
