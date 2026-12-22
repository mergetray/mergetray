// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import "./properties.js";

afterEach(() => vi.unstubAllGlobals());

it("sends a reset made during a save when the page reloads, to follow that save", async () => {
  document.body.innerHTML = '<p id="unwritten"></p>';
  const sent = [];
  let drop;
  vi.stubGlobal("fetch", (_url, { body, keepalive }) => {
    const asked = JSON.parse(body);
    if (!asked.rule) return Promise.resolve(Response.json([]));
    sent.push({ ...asked, keepalive });
    return new Promise((_answer, refuse) => (drop = refuse));
  });
  const here = "http://localhost:3000";
  const code = window.createCode({ ask: () => {}, headers: {}, stream: () => "1", page: () => here, frame: () => here });
  const home = { sheet: "/style.css", path: [".card"], index: 0, others: 0, zero: [] };

  code.write([{ name: "color", value: "tan", home }]);
  code.flush();
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  code.write([{ name: "color", value: null, home }]);
  // A browser drops the save that's on its way before it says the page is going.
  drop(new TypeError("Load failed"));
  await new Promise((done) => setTimeout(done));
  window.dispatchEvent(new Event("pagehide"));

  expect(sent[0].changes).toEqual([{ property: "color", value: "tan" }]);
  expect(sent[0].turn).toBeTruthy();
  expect(sent).toHaveLength(2);
  expect(sent[1]).toMatchObject({ rule: sent[0].rule, changes: [], written: null, after: sent[0].turn, keepalive: true });
});
