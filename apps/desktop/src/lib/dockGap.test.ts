// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";

import { closeGaps, openGap } from "./dockGap";

function group(width: number) {
  const element = document.createElement("div");
  element.className = "dv-groupview";
  Object.defineProperty(element, "offsetWidth", { value: width });
  Object.defineProperty(element, "offsetHeight", { value: 600 });
  const content = document.createElement("div");
  content.className = "dv-content-container";
  element.append(content);
  document.body.append(element);
  return element;
}

afterEach(() => {
  document.body.replaceChildren();
});

it("opens a gap on the group's edge, with a highlight the drop can land on", () => {
  const target = group(800);
  openGap(target, "left");
  expect(target.dataset["dropGap"]).toBe("left");
  expect(target.style.getPropertyValue("--dock-gap")).toBe("100px");
  // Inside the content container, so the drop target still finds the pointer.
  expect(target.querySelectorAll(".dv-content-container > .dock-drop-gap")).toHaveLength(1);
});

it("moves the gap to another edge without a second highlight", () => {
  const target = group(800);
  openGap(target, "left");
  openGap(target, "right");
  expect(target.dataset["dropGap"]).toBe("right");
  expect(target.querySelectorAll(".dock-drop-gap")).toHaveLength(1);
});

it("closes every gap but the one kept", () => {
  const first = group(800);
  const second = group(800);
  openGap(first, "left");
  openGap(second, "top");
  closeGaps(document, second);
  expect(first.dataset["dropGap"]).toBeUndefined();
  expect(first.querySelector(".dock-drop-gap")).toBeNull();
  expect(second.dataset["dropGap"]).toBe("top");
  closeGaps(document);
  expect(second.querySelector(".dock-drop-gap")).toBeNull();
});

it("opens Dockview's edge drop as a gap in the slot given for it", async () => {
  const { syncGaps } = await import("./dockGap");
  const first = group(800);
  const second = group(800);
  const overlay = document.createElement("div");
  overlay.className = "dv-drop-target-selection dv-drop-target-left";
  second.append(overlay);
  // The line between them is one slot, shown on the group before it.
  const shown = syncGaps(document, (over, edge) =>
    over === second && edge === "left" ? { group: first, edge: "right" } : { group: over, edge },
  );
  expect(shown).toBe(first);
  expect(first.dataset["dropGap"]).toBe("right");
  expect(first.querySelectorAll(".dock-drop-gap")).toHaveLength(1);
  expect(second.dataset["dropGap"]).toBeUndefined();
  expect(second.querySelector(".dock-drop-gap")).toBeNull();
});

it("closes the gap when the drop has no slot", async () => {
  const { syncGaps } = await import("./dockGap");
  const first = group(800);
  const second = group(800);
  const overlay = document.createElement("div");
  overlay.className = "dv-drop-target-selection dv-drop-target-left";
  second.append(overlay);
  openGap(first, "right");
  expect(syncGaps(document, () => null)).toBeNull();
  expect(first.dataset["dropGap"]).toBeUndefined();
  expect(first.querySelector(".dock-drop-gap")).toBeNull();
  expect(second.dataset["dropGap"]).toBeUndefined();
});

it("marks the space Dockview opens between tabs, as wide as the space", async () => {
  const { syncTabSlots } = await import("./dockGap");
  const strip = document.createElement("div");
  const [first, second] = [0, 1].map(() => {
    const tab = document.createElement("div");
    tab.className = "dv-tab";
    strip.append(tab);
    return tab;
  });
  document.body.append(strip);
  second?.classList.add("dv-tab--shifting");
  second?.style.setProperty("margin-left", "88px");
  // Only in the strip under the pointer: the strip a tab left keeps its
  // space open too, and that isn't where it lands.
  syncTabSlots(document, null);
  expect(second?.dataset["dropBefore"]).toBeUndefined();
  syncTabSlots(document, strip);
  expect(second?.dataset["dropBefore"]).toBe("");
  expect(second?.style.getPropertyValue("--dock-tab-slot")).toBe("88px");
  expect(first?.dataset["dropBefore"]).toBeUndefined();
  second?.style.setProperty("margin-left", "0px");
  syncTabSlots(document, strip);
  expect(second?.dataset["dropBefore"]).toBeUndefined();
});

it("covers each group's side edges, tab bar included, except the dragged tab's own group", async () => {
  const { addEdgeStrips, removeEdgeStrips } = await import("./dockGap");
  const source = group(800);
  const other = group(240);
  addEdgeStrips(document, source);
  expect(source.querySelectorAll(".dock-edge-strip")).toHaveLength(0);
  const strips = other.querySelectorAll(".dv-content-container > .dock-edge-strip");
  expect([...strips].map((strip) => strip.getAttribute("data-side"))).toEqual(["left", "right"]);
  expect(other.style.getPropertyValue("--dock-band")).toBe("80px");
  removeEdgeStrips(document);
  expect(document.querySelectorAll(".dock-edge-strip")).toHaveLength(0);
});

it("clears tab spacing left behind once a drag is over", async () => {
  const { clearTabSpaces } = await import("./dockGap");
  const tab = document.createElement("div");
  tab.className = "dv-tab dv-tab--shifting";
  tab.style.setProperty("margin-left", "120px");
  document.body.append(tab);
  clearTabSpaces(document);
  expect(tab.style.marginLeft).toBe("");
  expect(tab.classList.contains("dv-tab--shifting")).toBe(false);
});

it("sizes the slot to the space open right now, not the space it's animating to", async () => {
  const { syncTabSlots } = await import("./dockGap");
  const { vi } = await import("vitest");
  const strip = document.createElement("div");
  const tab = document.createElement("div");
  tab.className = "dv-tab dv-tab--shifting";
  tab.style.setProperty("margin-left", "88px");
  strip.append(tab);
  document.body.append(strip);
  const real = window.getComputedStyle.bind(window);
  const computed = vi.spyOn(window, "getComputedStyle").mockImplementation((element) => {
    const style = real(element);
    if (element !== tab) return style;
    return new Proxy(style, {
      get(target, key) {
        if (key === "marginLeft") return "30px";
        const value: unknown = Reflect.get(target, key);
        return value;
      },
    });
  });
  try {
    syncTabSlots(document, strip);
    expect(tab.style.getPropertyValue("--dock-tab-slot")).toBe("30px");
  } finally {
    computed.mockRestore();
  }
});

it("opens a gap the dock's full length as one highlight, and closes the rest", async () => {
  const { openDockGap } = await import("./dockGap");
  const dock = document.createElement("div");
  document.body.append(dock);
  const top = group(800);
  const bottom = group(400);
  const other = group(800);
  dock.append(top, bottom);
  openGap(other, "right");
  openDockGap(dock, [top, bottom], "left", 100, { left: 0, top: 0, width: 100, height: 800 });
  for (const target of [top, bottom]) {
    expect(target.dataset["dropGap"]).toBe("left");
    expect(target.style.getPropertyValue("--dock-gap")).toBe("100px");
    // The groups make room; the dock draws the one highlight.
    expect("dropSpan" in target.dataset).toBe(true);
  }
  expect(other.dataset["dropGap"]).toBeUndefined();
  const highlights = dock.querySelectorAll(":scope > .dock-span-gap");
  expect(highlights).toHaveLength(1);
  expect(highlights[0]?.getAttribute("style")).toContain("height: 800px");
  // Again: still one.
  openDockGap(dock, [top, bottom], "left", 100, { left: 0, top: 0, width: 100, height: 800 });
  expect(dock.querySelectorAll(".dock-span-gap")).toHaveLength(1);
  closeGaps(document);
  expect(dock.querySelectorAll(".dock-span-gap")).toHaveLength(0);
  expect("dropSpan" in top.dataset).toBe(false);
});
