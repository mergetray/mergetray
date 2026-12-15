import { describe, expect, it } from "vitest";

import { editsInView, seenEdits, type SeenTimers } from "./contextSeen";

const edit = (id: string, doc: string | null = null, revision = 1) => ({ id, doc, revision });
const ALL = Number.POSITIVE_INFINITY;

describe("edits in view", () => {
  it("is every edit to the stream's own doc when no issues are linked", () => {
    expect(editsInView([edit("a"), edit("b")], [], null, ALL)).toEqual(["a", "b"]);
  });

  it("is only the edits to the doc on screen", () => {
    const edits = [edit("own"), edit("one", "o/r#1"), edit("two", "o/r#2")];
    expect(editsInView(edits, ["o/r#1", "o/r#2"], "o/r#2", ALL)).toEqual(["two"]);
  });

  it("counts an edit to an unlinked doc as the first issue's", () => {
    const edits = [edit("own"), edit("gone", "o/r#9")];
    expect(editsInView(edits, ["o/r#1"], "o/r#1", ALL)).toEqual(["own", "gone"]);
  });

  it("skips edits newer than the text the editor has loaded", () => {
    const edits = [edit("old", null, 3), edit("new", null, 4)];
    expect(editsInView(edits, [], null, 3)).toEqual(["old"]);
  });
});

/** Timers that run only when the test moves time on. */
function clock() {
  let now = 0;
  let last = 0;
  const due = new Map<number, { at: number; run: () => void }>();
  const timers: SeenTimers = {
    setTimeout: (run, ms) => {
      last += 1;
      due.set(last, { at: now + ms, run });
      return last;
    },
    clearTimeout: (id) => {
      due.delete(id);
    },
  };
  const advance = (ms: number) => {
    now += ms;
    const ready = [...due].filter(([, timer]) => timer.at <= now);
    ready.sort(([, a], [, b]) => a.at - b.at);
    for (const [id, timer] of ready) {
      due.delete(id);
      timer.run();
    }
  };
  return { timers, advance };
}

/** A doc showing `shown`, whose sends succeed unless `fail` is set. */
function setup(shown: string[] = ["a"]) {
  const state = { shown, fail: false };
  const sends: string[][] = [];
  const { timers, advance } = clock();
  const seen = seenEdits({
    inView: () => state.shown,
    send: (ids) => {
      sends.push([...ids]);
      return state.fail ? Promise.reject(new Error("failed")) : Promise.resolve();
    },
    after: 5000,
    timers,
  });
  return { state, sends, seen, advance };
}

describe("seen edits", () => {
  it("clears what's in view once the doc has been on screen long enough, not before", () => {
    const { sends, seen, advance } = setup();
    seen.wait("a");
    advance(4999);
    expect(sends).toEqual([]);
    advance(1);
    expect(sends).toEqual([["a"]]);
  });

  it("keeps waiting through the same view, and starts over when it changes", () => {
    const { state, sends, seen, advance } = setup();
    seen.wait("a");
    advance(3000);
    seen.wait("a");
    advance(2000);
    expect(sends).toEqual([["a"]]);

    state.shown = ["a", "b"];
    seen.wait("a b");
    advance(3000);
    seen.wait("a b c");
    advance(3000);
    expect(sends).toEqual([["a"]]);
    advance(2000);
    expect(sends).toEqual([["a"], ["b"]]);
  });

  it("doesn't clear while the doc is off screen, and waits afresh when it's back", () => {
    const { sends, seen, advance } = setup();
    seen.wait("a");
    advance(3000);
    seen.wait(null);
    advance(10000);
    expect(sends).toEqual([]);
    seen.wait("a");
    advance(4999);
    expect(sends).toEqual([]);
    advance(1);
    expect(sends).toEqual([["a"]]);
  });

  it("clears at once when you type, and the timer doesn't send it again", () => {
    const { sends, seen, advance } = setup();
    seen.wait("a");
    seen.clear();
    expect(sends).toEqual([["a"]]);
    seen.clear();
    advance(5000);
    expect(sends).toEqual([["a"]]);
  });

  it("sends nothing when nothing's in view", () => {
    const { sends, seen, advance } = setup([]);
    seen.clear();
    seen.wait("");
    advance(5000);
    expect(sends).toEqual([]);
  });

  it("tries a failed send again on the next keystroke", async () => {
    const { state, sends, seen } = setup();
    state.fail = true;
    seen.clear();
    await new Promise((resolve) => setTimeout(resolve, 0));
    state.fail = false;
    seen.clear();
    expect(sends).toEqual([["a"], ["a"]]);
  });

  it("tries a failed send again after another wait, while the view stays the same", async () => {
    const { state, sends, seen, advance } = setup();
    state.fail = true;
    seen.wait("a");
    advance(5000);
    await new Promise((resolve) => setTimeout(resolve, 0));
    state.fail = false;
    advance(4999);
    expect(sends).toEqual([["a"]]);
    advance(1);
    expect(sends).toEqual([["a"], ["a"]]);
  });

  it("doesn't retry a failed send once the doc is off screen", async () => {
    const { state, sends, seen, advance } = setup();
    state.fail = true;
    seen.wait("a");
    advance(5000);
    seen.wait(null);
    await new Promise((resolve) => setTimeout(resolve, 0));
    advance(10000);
    expect(sends).toEqual([["a"]]);
  });

  it("stops waiting when stopped, and waits again for the same view after", () => {
    const { sends, seen, advance } = setup();
    seen.wait("a");
    seen.stop();
    advance(5000);
    expect(sends).toEqual([]);
    seen.wait("a");
    advance(5000);
    expect(sends).toEqual([["a"]]);
  });
});
