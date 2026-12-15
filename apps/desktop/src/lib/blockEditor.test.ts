// @vitest-environment happy-dom
import { expect, it, vi } from "vitest";

import { backend } from "../api";
import { createBlockEditor } from "./blockEditor";

it("keeps a linked image in the doc without embedding it", () => {
  const root = document.createElement("div");
  const markdown = "![Screenshot](https://example.test/screenshot.png)";
  const editor = createBlockEditor(root, markdown, { label: "Context", onChange: () => undefined });

  try {
    expect(root.querySelector("img")).toBeNull();
    expect(root.querySelector<HTMLButtonElement>("button.prose-link")?.title).toBe(
      "https://example.test/screenshot.png",
    );
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
  }
});

it("preserves linked and uploaded images when cutting and pasting over selected blocks", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const markdown =
    "## Images\n\n![Screenshot](https://example.test/screenshot.png)\n\n![](/uploads/image.png)";
  const editor = createBlockEditor(host, markdown, { label: "Context", onChange: () => undefined });
  const clipboardData = new DataTransfer();
  const root = host.querySelector<HTMLElement>(".ed");
  const selectAll = () => {
    root?.focus();
    root?.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true }));
  };

  try {
    selectAll();
    root?.dispatchEvent(new ClipboardEvent("cut", { bubbles: true, clipboardData }));
    expect(editor.markdown()).toBe("");
    selectAll();
    root?.dispatchEvent(new ClipboardEvent("paste", { clipboardData }));
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("adds every uploaded image, in order, starting at the empty image block", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Before\n\n![]()\n\nAfter", {
    label: "Context",
    onChange: () => undefined,
    images: {
      upload: () => Promise.resolve(["/uploads/one.png", "/uploads/two.png", "/uploads/three.png"]),
      show: (path) => Promise.resolve(path),
    },
  });

  try {
    host.querySelector<HTMLElement>("[data-ed=imgpick]")?.click();
    const choose = document.querySelector<HTMLButtonElement>(".imgpick [data-pk=upload]");
    expect(choose?.textContent).toBe("Choose images");
    choose?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(editor.markdown()).toBe(
      "Before\n\n![](/uploads/one.png)\n\n![](/uploads/two.png)\n\n![](/uploads/three.png)\n\nAfter",
    );
  } finally {
    editor.destroy();
    host.remove();
  }
});

/** Lay the doc's blocks out 20px tall with 20px gaps, as the browser would. */
function layOut(host: HTMLElement) {
  host.querySelectorAll<HTMLElement>(".ed > .blk").forEach((block, index) => {
    block.getBoundingClientRect = () => new DOMRect(0, index * 40, 400, 20);
  });
}

it("adds dropped images, in order, between the blocks they were dropped between", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "One\n\nTwo", {
    label: "Context",
    onChange: () => undefined,
  });

  try {
    layOut(host);
    editor.fileDragOver(35);
    expect(document.querySelector(".dropline")).not.toBeNull();
    const add = editor.fileDrop(35);
    expect(document.querySelector(".dropline")).toBeNull();
    add(["/uploads/one.png", "/uploads/two.png"]);
    expect(editor.markdown()).toBe("One\n\n![](/uploads/one.png)\n\n![](/uploads/two.png)\n\nTwo");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps dropped images where they were dropped while they upload", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "One\n\nTwo", {
    label: "Context",
    onChange: () => undefined,
  });

  try {
    layOut(host);
    const add = editor.fileDrop(5);
    void editor.append("Three", false);
    add(["/uploads/one.png"]);
    expect(editor.markdown()).toBe("![](/uploads/one.png)\n\nOne\n\nTwo\n\nThree");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("fills a blank doc with dropped images", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "", { label: "Context", onChange: () => undefined });

  try {
    layOut(host);
    editor.fileDrop(100)(["/uploads/one.png"]);
    expect(editor.markdown()).toBe("![](/uploads/one.png)");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("stops showing where files would land when the drag leaves", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "One", { label: "Context", onChange: () => undefined });

  try {
    layOut(host);
    editor.fileDragOver(30);
    editor.fileDragLeave();
    expect(document.querySelector(".dropline")).toBeNull();
  } finally {
    editor.destroy();
    host.remove();
  }
});

function keydown(target: Element, init: KeyboardEventInit): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event;
}

it("in a dialog, leaves ⌘↩ to the dialog instead of splitting the paragraph", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "One\n\nTwo", {
    label: "Description",
    onChange: () => undefined,
    inDialog: true,
  });
  const reached = vi.fn((event: KeyboardEvent) => event.defaultPrevented);
  document.addEventListener("keydown", reached);

  try {
    const ce = host.querySelector<HTMLElement>(".ce");
    const text = ce?.firstChild;
    if (!ce || !text) throw new Error("Expected a paragraph with text");
    // The caret mid-word, where Enter would split the paragraph.
    const range = document.createRange();
    range.setStart(text, 1);
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);

    keydown(ce, { key: "Enter", metaKey: true });
    expect(reached).toHaveBeenCalledTimes(1);
    expect(reached).toHaveReturnedWith(false);
    editor.flush();
    expect(editor.markdown()).toBe("One\n\nTwo");
  } finally {
    document.removeEventListener("keydown", reached);
    editor.destroy();
    host.remove();
  }
});

it("in a dialog, leaves ⌘↩ to the dialog inside a collapsible section too", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const markdown = "<details open>\n<summary>More</summary>\n\n- [ ] Task\n\n</details>";
  const editor = createBlockEditor(host, markdown, {
    label: "Description",
    onChange: () => undefined,
    inDialog: true,
  });
  const reached = vi.fn((event: KeyboardEvent) => event.defaultPrevented);
  document.addEventListener("keydown", reached);

  try {
    const ce = host.querySelector<HTMLElement>(".tg-body .ce");
    const text = ce?.firstChild;
    if (!ce || !text) throw new Error("Expected a task inside the section");
    const range = document.createRange();
    range.setStart(text, 1);
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);

    keydown(ce, { key: "Enter", metaKey: true });
    expect(reached).toHaveBeenCalledTimes(1);
    expect(reached).toHaveReturnedWith(false);
    editor.flush();
    // The task isn't checked.
    expect(editor.markdown()).toBe(markdown);
  } finally {
    document.removeEventListener("keydown", reached);
    editor.destroy();
    host.remove();
  }
});

it("in a dialog, lets Escape from a table cell reach the dialog", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "| A | B |\n| --- | --- |\n| 1 | 2 |", {
    label: "Description",
    onChange: () => undefined,
    inDialog: true,
  });
  const reached = vi.fn((event: KeyboardEvent) => event.defaultPrevented);
  document.addEventListener("keydown", reached);

  try {
    const cell = host.querySelector<HTMLElement>(".cell");
    if (!cell) throw new Error("Expected a table cell");
    cell.focus();
    keydown(cell, { key: "Escape" });
    expect(reached).toHaveBeenCalledTimes(1);
    expect(reached).toHaveReturnedWith(false);
    // The table isn't selected as a block: Escape went to the dialog.
    expect(host.querySelector(".ed")?.classList.contains("blocksel")).toBe(false);
  } finally {
    document.removeEventListener("keydown", reached);
    editor.destroy();
    host.remove();
  }
});

it("in a dialog, keeps Escape while blocks are selected, to clear the selection", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "One\n\nTwo", {
    label: "Description",
    onChange: () => undefined,
    inDialog: true,
  });
  const root = host.querySelector<HTMLElement>(".ed");

  try {
    if (!root) throw new Error("Expected the editor");
    root.focus();
    keydown(root, { key: "a", metaKey: true });
    expect(root.classList.contains("blocksel")).toBe(true);
    const escape = keydown(root, { key: "Escape" });
    expect(escape.defaultPrevented).toBe(true);
    expect(root.classList.contains("blocksel")).toBe(false);
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("opens Cmd-clicked links through backend.openUrl rather than window.open", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Read [the docs](https://example.test/docs).", {
    label: "Context",
    onChange: () => undefined,
  });
  const openUrl = vi.spyOn(backend, "openUrl").mockResolvedValue(undefined);
  const windowOpen = vi.spyOn(window, "open").mockReturnValue(null);

  try {
    const link = host.querySelector<HTMLAnchorElement>(".ce a");
    expect(link?.href).toBe("https://example.test/docs");
    link?.dispatchEvent(
      new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }),
    );
    expect(openUrl).toHaveBeenCalledWith("https://example.test/docs");
    expect(windowOpen).not.toHaveBeenCalled();
  } finally {
    openUrl.mockRestore();
    windowOpen.mockRestore();
    editor.destroy();
    host.remove();
  }
});
