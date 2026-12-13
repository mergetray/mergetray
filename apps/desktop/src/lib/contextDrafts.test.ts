import { describe, expect, it } from "vitest";

import { createDrafts } from "./contextDrafts";

/** A send whose calls wait until the test settles them. */
function deferredSend() {
  const calls: { text: string; ok: () => void; fail: (error: Error) => void }[] = [];
  const send = (text: string) =>
    new Promise<void>((resolve, reject) => {
      calls.push({ text, ok: resolve, fail: reject });
    });
  return { calls, send };
}

describe("context drafts", () => {
  it("keeps a failed draft, and saves it on retry", async () => {
    const drafts = createDrafts();
    const { calls, send } = deferredSend();
    const saving = drafts.save("s", "next", send);
    calls[0]?.fail(new Error("disk full"));
    await expect(saving).rejects.toThrow("disk full");
    expect(drafts.held("s")).toBe("next");
    const retrying = drafts.retry("s", send);
    expect(calls[1]?.text).toBe("next");
    calls[1]?.ok();
    await expect(retrying).resolves.toBe("next");
    expect(drafts.held("s")).toBeNull();
  });

  it("sends one save at a time, ending on the newest text", async () => {
    const drafts = createDrafts();
    const { calls, send } = deferredSend();
    const first = drafts.save("s", "one", send);
    const second = drafts.save("s", "two", send);
    const third = drafts.save("s", "three", send);
    expect(calls.map((call) => call.text)).toEqual(["one"]);
    await expect(second).resolves.toBeNull();
    await expect(third).resolves.toBeNull();
    calls[0]?.ok();
    await Promise.resolve();
    await Promise.resolve();
    expect(calls.map((call) => call.text)).toEqual(["one", "three"]);
    expect(drafts.held("s")).toBe("three");
    calls[1]?.ok();
    await expect(first).resolves.toBe("three");
    expect(drafts.held("s")).toBeNull();
  });

  it("keeps the newest text when a save fails with another waiting", async () => {
    const drafts = createDrafts();
    const { calls, send } = deferredSend();
    const first = drafts.save("s", "one", send);
    void drafts.save("s", "two", send);
    calls[0]?.fail(new Error("offline"));
    await expect(first).rejects.toThrow("offline");
    expect(drafts.held("s")).toBe("two");
  });
});
