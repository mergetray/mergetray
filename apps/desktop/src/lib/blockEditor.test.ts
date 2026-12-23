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

it("hides HTML comments and saves them where they were", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const markdown =
    "<!-- release notes by coderabbit.ai -->\n\n## Summary by CodeRabbit\n\nNotes\n\n<!-- end of release notes -->";
  const editor = createBlockEditor(host, markdown, {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    expect(host.textContent).not.toContain("<!--");
    expect(host.textContent).toContain("Summary by CodeRabbit");
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps an HTML comment that is a block's only content when the doc syncs", () => {
  const docs = ["- <!-- x -->\n\nText", "## <!-- x -->\n\nText", "> <!-- x -->\n\nText"];
  for (const markdown of docs) {
    const host = document.body.appendChild(document.createElement("div"));
    const editor = createBlockEditor(host, markdown, {
      label: "Description",
      onChange: () => undefined,
    });
    const text = [...host.querySelectorAll<HTMLElement>(".ce")].at(-1)?.firstChild;

    try {
      if (!text) throw new Error("the doc's blocks didn't render");
      // An edit elsewhere syncs every block from the screen, the comment's one too.
      text.textContent = "Text!";
      expect(editor.markdown()).toBe(`${markdown}!`);
    } finally {
      editor.destroy();
      host.remove();
    }
  }
});

it("keeps an HTML comment when its block is typed in and emptied again", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const markdown = "- <!-- x -->\n\nText";
  const editor = createBlockEditor(host, markdown, {
    label: "Description",
    onChange: () => undefined,
  });
  const root = host.querySelector<HTMLElement>(".ed");
  const item = host.querySelector<HTMLElement>(".ce");

  try {
    if (!root || !item) throw new Error("the doc's blocks didn't render");
    root.focus();
    const range = document.createRange();
    range.setStart(item, 0);
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    // A character typed and deleted leaves the browser's <br> beside the comment.
    item.appendChild(document.createElement("br"));
    item.dispatchEvent(
      new InputEvent("input", { bubbles: true, inputType: "deleteContentBackward" }),
    );
    expect(item.querySelector("br")).toBeNull();
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps an HTML comment when text around it in one block is deleted", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro <!-- m --> tail\n\nNext", {
    label: "Description",
    onChange: () => undefined,
  });
  const root = host.querySelector<HTMLElement>(".ed");
  const ce = host.querySelector<HTMLElement>(".ce");

  try {
    const start = ce?.firstChild;
    const end = ce?.lastChild;
    if (!root || !ce || !start || !end) throw new Error("the doc's blocks didn't render");
    root.focus();
    // The browser deletes a selection inside one block itself, comment node and all.
    const range = document.createRange();
    range.setStart(start, 4);
    range.setEnd(end, 2);
    range.deleteContents();
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    ce.dispatchEvent(
      new InputEvent("input", { bubbles: true, inputType: "deleteContentBackward" }),
    );
    const saved = editor.markdown();
    expect(saved).toContain("<!-- m -->");
    expect(saved).toContain("Intrail");
    expect(host.textContent).not.toContain("<!--");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps HTML comments when the blocks around them are cut, without copying them", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro\n\n<!-- marker -->\nNotes", {
    label: "Description",
    onChange: () => undefined,
  });
  const clipboardData = new DataTransfer();
  const root = host.querySelector<HTMLElement>(".ed");

  try {
    root?.focus();
    root?.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true }));
    root?.dispatchEvent(new ClipboardEvent("cut", { bubbles: true, clipboardData }));
    expect(clipboardData.getData("text/plain")).toBe("Intro\n\nNotes");
    expect(editor.markdown()).toBe("<!-- marker -->");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps HTML comments when a text selection across their block is deleted", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro\n\n<!-- marker -->\nNotes\n\nOutro", {
    label: "Description",
    onChange: () => undefined,
  });
  const root = host.querySelector<HTMLElement>(".ed");
  const texts = [...host.querySelectorAll<HTMLElement>(".ce")].map((ce) => ce.firstChild);

  try {
    const [intro, , outro] = texts;
    if (!root || !intro || !outro) throw new Error("the doc's blocks didn't render");
    root.focus();
    const range = document.createRange();
    range.setStart(intro, 3);
    range.setEnd(outro, 1);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(editor.markdown()).toBe("Intutro\n\n<!-- marker -->");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps a trailing HTML comment when text is pasted into its empty paragraph", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Notes\n\n<!-- end -->", {
    label: "Description",
    onChange: () => undefined,
  });
  const root = host.querySelector<HTMLElement>(".ed");
  const last = [...host.querySelectorAll<HTMLElement>(".ce")].at(-1);
  const clipboardData = new DataTransfer();
  clipboardData.setData("text/plain", "One\n\nTwo");

  try {
    if (!root || !last) throw new Error("the doc's blocks didn't render");
    root.focus();
    const range = document.createRange();
    range.setStart(last, 0);
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    root.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData }));
    expect(editor.markdown()).toBe("Notes\n\n<!-- end -->\nOne\n\nTwo");
  } finally {
    editor.destroy();
    host.remove();
  }
});

function editorWith(markdown: string) {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, markdown, {
    label: "Description",
    onChange: () => undefined,
  });
  const root = host.querySelector<HTMLElement>(".ed");
  if (!root) throw new Error("the editor didn't render");
  const selectAll = () => {
    root.focus();
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true }));
  };
  const done = () => {
    editor.destroy();
    host.remove();
  };
  return { editor, root, selectAll, done };
}

const count = (text: string, part: string) => text.split(part).length - 1;

it("keeps HTML comments inside the text of blocks that are cut, without copying them", () => {
  const { editor, root, selectAll, done } = editorWith("Intro\n\nNotes <!-- marker --> end");
  const clipboardData = new DataTransfer();

  try {
    selectAll();
    root.dispatchEvent(new ClipboardEvent("cut", { bubbles: true, clipboardData }));
    expect(clipboardData.getData("text/plain")).not.toContain("<!--");
    expect(clipboardData.getData("text/html")).not.toContain("<!--");
    expect(editor.markdown()).toBe("<!-- marker -->");
  } finally {
    done();
  }
});

it("keeps HTML comments inside the text a selection across blocks deletes", () => {
  const { editor, root, done } = editorWith("Intro <!-- a --> more\n\nOutro");
  const [intro, outro] = [...root.querySelectorAll<HTMLElement>(".ce")].map((ce) => ce.firstChild);

  try {
    if (!intro || !outro) throw new Error("the doc's blocks didn't render");
    root.focus();
    const range = document.createRange();
    range.setStart(intro, 2);
    range.setEnd(outro, 1);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(count(editor.markdown(), "<!-- a -->")).toBe(1);
  } finally {
    done();
  }
});

it("duplicates blocks without the HTML comments inside their text", () => {
  const { editor, root, selectAll, done } = editorWith(
    "A <!-- marker --> B\n\n| x <!-- cell --> |\n| --- |\n| y |",
  );

  try {
    selectAll();
    root.dispatchEvent(new KeyboardEvent("keydown", { key: "d", metaKey: true }));
    const saved = editor.markdown();
    expect(count(saved, "A <!-- marker --> B")).toBe(1);
    expect(count(saved, "A  B")).toBe(1);
    expect(count(saved, "<!-- marker -->")).toBe(1);
    expect(count(saved, "<!-- cell -->")).toBe(1);
  } finally {
    done();
  }
});

it("duplicates on ⌘D, and leaves ⌘⇧D to the app", () => {
  const { editor, root, selectAll, done } = editorWith("One");

  try {
    const ce = root.querySelector<HTMLElement>(".ce");
    const text = ce?.firstChild;
    if (!ce || !text) throw new Error("Expected a paragraph with text");
    const range = document.createRange();
    range.setStart(text, 1);
    range.collapse(true);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);

    // With the caret in a block.
    expect(keydown(ce, { key: "D", metaKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    expect(count(editor.markdown(), "One")).toBe(1);
    expect(keydown(ce, { key: "d", metaKey: true }).defaultPrevented).toBe(true);
    expect(count(editor.markdown(), "One")).toBe(2);

    // With whole blocks selected.
    selectAll();
    expect(keydown(root, { key: "D", metaKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    expect(count(editor.markdown(), "One")).toBe(2);
    expect(keydown(root, { key: "d", metaKey: true }).defaultPrevented).toBe(true);
    expect(count(editor.markdown(), "One")).toBe(4);
  } finally {
    done();
  }
});

it("copies selected blocks without the HTML comments inside their text", () => {
  const markdown = "**A<!-- one --><!-- two -->B** `<!-- literal -->`";
  const { editor, root, selectAll, done } = editorWith(markdown);
  const clipboardData = new DataTransfer();

  try {
    selectAll();
    root.dispatchEvent(new ClipboardEvent("copy", { bubbles: true, clipboardData }));
    expect(clipboardData.getData("text/plain")).toBe("**AB** `<!-- literal -->`");
    expect(clipboardData.getData("text/html")).not.toContain("<!--");
    expect(editor.markdown()).toBe(markdown);
  } finally {
    done();
  }
});

it("keeps HTML comments inside a block's text when it turns into code", () => {
  const { editor, root, selectAll, done } = editorWith("A <!-- marker --> B");

  try {
    selectAll();
    root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "8", code: "Digit8", metaKey: true, altKey: true }),
    );
    const saved = editor.markdown();
    expect(saved).toContain("```");
    expect(count(saved, "<!-- marker -->")).toBe(1);
    expect(saved.indexOf("<!-- marker -->")).toBeLessThan(saved.indexOf("```"));
  } finally {
    done();
  }
});

it("shows raw HTML as GitHub does and saves it as written", async () => {
  const footer =
    '<p align="center"><img alt="Shot" src="https://x.test/shot.png"></p>\n<sup><a href="https://x.test/pr">Open in [code]smith</a> · Tag <code>@bot</code>.</sup>';
  const markdown = `Intro\n\n${footer}`;
  const host = document.body.appendChild(document.createElement("div"));
  const loaded: string[] = [];
  const editor = createBlockEditor(host, markdown, {
    label: "Description",
    onChange: () => undefined,
    remoteImages: (url) => {
      loaded.push(url);
      return Promise.resolve("data:image/png;base64,AAAA");
    },
  });

  try {
    const block = host.querySelector<HTMLElement>(".blk.t-html");
    expect(block?.getAttribute("contenteditable")).toBe("false");
    expect(block?.textContent).not.toContain("<");
    expect(block?.querySelector("a")?.textContent).toBe("Open in [code]smith");
    expect(block?.querySelector("code")?.textContent).toBe("@bot");
    expect(loaded).toEqual(["https://x.test/shot.png"]);
    await vi.waitFor(() => {
      expect(block?.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
    });
    expect(block?.querySelector("img")?.alt).toBe("Shot");
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("shows raw HTML images by their alt text when it can't load them", () => {
  const { root, editor, done } = editorWith('<img alt="Shot" src="https://x.test/shot.png">');

  try {
    expect(root.querySelector(".t-html img")).toBeNull();
    expect(root.querySelector(".t-html")?.textContent).toContain("Shot");
    expect(editor.markdown()).toBe('<img alt="Shot" src="https://x.test/shot.png">');
  } finally {
    done();
  }
});
