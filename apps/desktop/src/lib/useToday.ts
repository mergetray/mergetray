import { useSyncExternalStore } from "react";

import { startOfDay } from "./format";

/**
 * Local midnight of today, changing when the day does, so stamps that drop
 * the date for today don't go stale in a view left open overnight.
 */
export function useToday(): number {
  return useSyncExternalStore(subscribe, today, today);
}

function today(): number {
  return startOfDay(Date.now());
}

function subscribe(onChange: () => void): () => void {
  let timer: ReturnType<typeof setTimeout>;
  const schedule = () => {
    clearTimeout(timer);
    // A moment past the next local midnight (by calendar, so DST days work).
    const next = new Date(Date.now());
    next.setDate(next.getDate() + 1);
    next.setHours(0, 0, 1, 0);
    timer = setTimeout(() => {
      onChange();
      schedule();
    }, next.getTime() - Date.now());
  };
  // Timers can stall while the machine sleeps; recheck when it wakes.
  const recheck = () => {
    onChange();
    schedule();
  };
  schedule();
  window.addEventListener("focus", recheck);
  document.addEventListener("visibilitychange", recheck);
  return () => {
    clearTimeout(timer);
    window.removeEventListener("focus", recheck);
    document.removeEventListener("visibilitychange", recheck);
  };
}
