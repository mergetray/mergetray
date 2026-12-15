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

it("hides HTML comments but keeps them in the markdown", () => {
  const root = document.createElement("div");
  const markdown = "Intro\n\n<!-- marker -->\n\nBody\n\n<!-- end -->";
  const editor = createBlockEditor(root, markdown, {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    expect(root.textContent).not.toContain("marker");
    expect(root.textContent).not.toContain("<!--");
    expect(editor.markdown()).toBe(markdown);
  } finally {
    editor.destroy();
  }
});

it("keeps a hidden comment when Backspace joins the blocks around it", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro\n\n<!-- marker -->\n\nBody", {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    const body = [...host.querySelectorAll<HTMLElement>(".ce")].find(
      (ce) => ce.textContent === "Body",
    );
    const text = body?.firstChild;
    if (!body || !text) throw new Error("No Body block");
    host.querySelector<HTMLElement>(".ed")?.focus();
    document.getSelection()?.setPosition(text, 0);
    body.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(editor.markdown()).toBe("<!-- marker -->\n\nIntroBody");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps a trailing hidden comment when Backspace removes an empty paragraph after a divider", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "---\n\n<!-- end -->", {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    const empty = host.querySelector<HTMLElement>(".ce");
    if (!empty) throw new Error("No trailing paragraph");
    host.querySelector<HTMLElement>(".ed")?.focus();
    document.getSelection()?.setPosition(empty, 0);
    empty.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(editor.markdown()).toContain("<!-- end -->");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps hidden comments when deleting a cross-block selection", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro\n\n<!-- marker -->\n\nMiddle\n\nOutro", {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    const ces = [...host.querySelectorAll<HTMLElement>(".ce")];
    const intro = ces[0]?.firstChild;
    const outro = ces[2]?.firstChild;
    if (!intro || !outro) throw new Error("Missing blocks");
    const root = host.querySelector<HTMLElement>(".ed");
    root?.focus();
    const range = document.createRange();
    range.setStart(intro, 2);
    range.setEnd(outro, 2);
    const sel = document.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
    root?.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(editor.markdown()).toBe("<!-- marker -->\n\nIntro");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it("keeps hidden comments when deleting all selected blocks", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "Intro\n\n<!-- marker -->\n\nBody\n\n<!-- end -->", {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    const root = host.querySelector<HTMLElement>(".ed");
    root?.focus();
    root?.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true, bubbles: true }));
    root?.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    expect(editor.markdown()).toBe("<!-- marker -->\n\n<!-- end -->");
  } finally {
    editor.destroy();
    host.remove();
  }
});

it.each(["First\n\nSecond", "<!-- pasted -->\n\nFirst", "<!-- pasted -->"])(
  "keeps hidden comments when pasting %s and appending text",
  async (paste) => {
    const host = document.body.appendChild(document.createElement("div"));
    const editor = createBlockEditor(host, "<!-- marker -->", {
      label: "Description",
      onChange: () => undefined,
    });

    try {
      const ce = host.querySelector<HTMLElement>(".ce");
      if (!ce) throw new Error("No paragraph");
      const root = host.querySelector<HTMLElement>(".ed");
      root?.focus();
      document.getSelection()?.setPosition(ce, 0);
      const clipboardData = new DataTransfer();
      clipboardData.setData("text/plain", paste);
      ce.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData }));
      expect(host.textContent).not.toContain("<!--");
      await editor.append("Body", false);
      expect(editor.markdown()).toBe(`<!-- marker -->\n\n${paste}\n\nBody`);
    } finally {
      editor.destroy();
      host.remove();
    }
  },
);

it("does not duplicate hidden comments when duplicating a block", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const editor = createBlockEditor(host, "<!-- marker -->\n\nBody", {
    label: "Description",
    onChange: () => undefined,
  });

  try {
    const body = host.querySelector<HTMLElement>(".ce");
    const text = body?.firstChild;
    if (!body || !text) throw new Error("No Body block");
    host.querySelector<HTMLElement>(".ed")?.focus();
    document.getSelection()?.setPosition(text, 0);
    body.dispatchEvent(new KeyboardEvent("keydown", { key: "d", metaKey: true, bubbles: true }));
    expect(editor.markdown()).toBe("<!-- marker -->\n\nBody\n\nBody");
  } finally {
    editor.destroy();
    host.remove();
  }
});
