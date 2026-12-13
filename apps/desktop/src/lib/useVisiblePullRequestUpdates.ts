import { closestDialog } from "./keyboardTargets";
import { windowOf } from "./realms";
import { useEffect, useRef } from "react";
import { useDispatch } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";

export function useVisiblePullRequestUpdates<T extends HTMLElement>(
  detail: StreamDetail | undefined,
  eventId?: string,
) {
  const read = useDispatch(undefined, { quiet: true });
  const card = useRef<T>(null);
  // Preserve explicit Mark unread until the card is opened again.
  const acknowledged = useRef(new Set<string>());
  useEffect(() => {
    const element = card.current;
    if (element === null || detail === undefined) return;
    const view = windowOf(element);
    const doc = view.document;
    const unread = detail.summary.unreadSources
      .filter((source) => source.type === "pull_request_update")
      .filter((source) => eventId === undefined || source.eventId === eventId);
    for (const source of detail.readSources) {
      if (
        source.type === "pull_request_update" &&
        (eventId === undefined || source.eventId === eventId) &&
        !unread.some((item) => item.eventId === source.eventId)
      )
        acknowledged.current.add(source.eventId);
    }
    const sources = unread.filter((source) => !acknowledged.current.has(source.eventId));
    if (sources.length === 0) return;
    let visible = false;
    const acknowledge = () => {
      if (
        !visible ||
        !doc.hasFocus() ||
        doc.visibilityState !== "visible" ||
        closestDialog(doc.activeElement)
      )
        return;
      for (const source of sources) {
        acknowledged.current.add(source.eventId);
      }
      read.mutate({
        type: "set_sources_read",
        streamId: detail.summary.stream.id,
        sources,
        read: true,
      });
      visible = false;
    };
    const observer = new view.IntersectionObserver(
      ([entry]) => {
        visible = entry?.intersectionRatio === 1;
        acknowledge();
      },
      { threshold: 1 },
    );
    observer.observe(element);
    view.addEventListener("focus", acknowledge);
    doc.addEventListener("visibilitychange", acknowledge);
    doc.addEventListener("focusin", acknowledge);
    return () => {
      observer.disconnect();
      view.removeEventListener("focus", acknowledge);
      doc.removeEventListener("visibilitychange", acknowledge);
      doc.removeEventListener("focusin", acknowledge);
    };
  }, [detail, eventId, read]);
  return { card, read };
}
