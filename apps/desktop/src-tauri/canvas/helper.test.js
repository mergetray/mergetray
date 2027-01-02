import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const source = readFileSync(new URL("./helper.js", import.meta.url), "utf8");

describe("what the helper changes in a page", () => {
  // React and other frameworks own the root's attributes. Changing them
  // before the page hydrates is a mismatch they won't patch up.
  it("never writes the root element's style attribute", () => {
    expect(source).not.toMatch(/\broot\.style\b/);
    expect(source).not.toMatch(/documentElement\.style\b/);
    expect(source).not.toMatch(/\broot\.setAttribute\(/);
  });

  it("keeps what it sets on the root in a style element of its own", () => {
    expect(source).toMatch(/createElement\("style"\)/);
  });
});

describe("hiding and locking a layer", () => {
  // Hiding and locking are the canvas's view of the page, not edits: they
  // never touch an element's style attribute, which edits are read from.
  it("marks the element with attributes of its own, styled from its own style element", () => {
    expect(source).toMatch(/data-mergetray-hidden/);
    expect(source).toMatch(/data-mergetray-locked/);
    expect(source).toMatch(/\[data-mergetray-hidden\][^{]*\{[^}]*visibility: hidden !important/);
    expect(source).toMatch(/\[data-mergetray-locked\][^{]*\{[^}]*pointer-events: none !important/);
    expect(source).not.toMatch(/style\.visibility\s*=/);
    expect(source).not.toMatch(/style\.pointerEvents\s*=/);
  });

  it("answers the canvas's view message and says so in the rows", () => {
    expect(source).toMatch(/data\.type === "view"/);
    expect(source).toMatch(/rows\.push\(\{[^}]*\bhidden\b[^}]*\blocked\b/);
  });
});

describe("a sketch's board", () => {
  // The dev server's own indicators change the page while it builds: only
  // the board rendering again may take a gesture's preview off.
  it("counts only changes on the board as its render", () => {
    expect(source).toMatch(/if \(!onBoard\(change\)\) continue;/);
    expect(source).toMatch(/const BOARD_ROOT = "\[data-mt-board\], \[data-mt-alone\]"/);
  });

  // The canvas's text editor is in the canvas's document, without the app's fonts: the page
  // sends the files its texts use, once each, fetched from its own origin.
  it("shares the font files its texts use with the canvas", () => {
    expect(source).toMatch(/for \(const name of familyNames\(style\.fontFamily\)\) families\.add\(name\);/);
    expect(source).toMatch(/if \(!family \|\| !families\.has\(family\)\) continue;/);
    expect(source).toMatch(/if \(fontsShared\.has\(key\)\) continue;/);
    expect(source).toMatch(/faces\.push\(\{ family, data: await answer\.arrayBuffer\(\), descriptors \}\)/);
    expect(source).toMatch(/tell\(\{ type: "board-fonts", faces \}\)/);
  });
});

describe("a layer moved on a board", () => {
  // A lifted layer goes over every other layer only when the canvas asks
  // (raise), so moving a frame doesn't cover the layers in front of it.
  it("raises a layer only when asked, and lowers it again", () => {
    expect(source).toMatch(/if \(raise === true && !element\.style\.getPropertyValue\("z-index"\)\)/);
    expect(source).toMatch(/else if \(raise === false && element\.style\.getPropertyValue\("z-index"\)\) \{\s*element\.style\.removeProperty\("z-index"\);/);
    expect(source).not.toMatch(/if \(lift !== undefined\) \{\s*\/\/[^\n]*\n\s*if \(!element\.style\.getPropertyValue\("z-index"\)\)/);
  });
});

describe("a board's rows in Layers", () => {
  // As a design tool lists them: the layer in front (last in the page) first,
  // in every frame too. sketches.js's drops (board.js layerDrop) count on it.
  it("lists each level front first", () => {
    expect(source).toMatch(/const frontFirst = \(element\) => layersIn\(element\)\.reverse\(\);/);
    expect(source).toMatch(/const children = boarding \? frontFirst\(element\) : inside\(element\);/);
    expect(source).toMatch(/if \(boarding\) for \(const each of frontFirst\(top\)\) add\(each, 0, 0\);/);
  });
});

describe("text being typed on a board", () => {
  // The canvas types over the layer in an editor of its own: a render (an
  // inspector change) takes previews off, but not the layer's hiding.
  it("hides the held layer again whenever previews come off", () => {
    expect(source).toMatch(/data\.type === "board-hold"/);
    expect(source).toMatch(/const typed = held \? find\(held\) : null;\s*if \(typed\) \{\s*typed\.style\.setProperty\("visibility", "hidden"\);/);
  });
});

describe("a board write that failed", () => {
  // The inspector's text is on the page before the write; a refused write
  // takes it back, and forgets what was asked so asking again is a change.
  it("puts text back and forgets the asks only when the canvas says it failed", () => {
    expect(source).toMatch(/clearAll\(data\.failed === true\)/);
    expect(source).toMatch(/if \(name === "#text" && failed\)/);
    expect(source).toMatch(/if \(failed\) \{\s*const home = ruled\(element, name\);\s*ownAsks\.get\(element\)\?\.delete\(name\);/);
  });
});

describe("several layers selected on a board", () => {
  // A render can make a layer's element again: the inspector's next change
  // must still reach every selected layer, so they're kept by id.
  it("keeps the others selected by their layer ids, and finds them for each change", () => {
    expect(source).toMatch(/const alsoElements = \(\) => alsoSelected\.map\(layerOf\)\.filter\(Boolean\);/);
    expect(source).toMatch(/return \[element, \.\.\.alsoElements\(\)\];/);
    expect(source).not.toMatch(/alsoSelected\.filter\(\(each\) => each\.isConnected\)/);
  });
});

describe("highlighting where a token page's value is used", () => {
  // Like hiding and locking, the outline is the canvas's view of the page:
  // an attribute of its own, styled from the helper's style element.
  it("marks matching elements with an attribute of its own and clears it after", () => {
    expect(source).toMatch(/data\.type === "highlight"/);
    expect(source).toMatch(/data-mergetray-token/);
    expect(source).toMatch(/\[data-mergetray-token\][^{]*\{[^}]*outline:/);
    expect(source).toMatch(/removeAttribute\("data-mergetray-token"\)/);
  });
});

describe("the selected layer while a move renders it", () => {
  // Moved into another draft, its element goes before the new one comes: it's
  // waited for by its id, with the others selected, rather than let go.
  it("waits for the same layer instead of selecting nothing", () => {
    expect(source).toMatch(/waitingSelect = \{ node, nodes: \[node, \.\.\.alsoSelected\] \};\s*marks\.selected = null;/);
    expect(source).toMatch(/if \(waitingSelect && find\(waitingSelect\.node\)\) boardSelect\(waitingSelect\);/);
  });
});

describe("a sketch's Layers with nothing selected", () => {
  const canvas = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");
  // The helper starts before the page has a body: the board's tree is said
  // once there's one, again as the board renders, and whenever the canvas asks.
  it("says the board's whole tree without a selection", () => {
    expect(source).toMatch(/const tellTree = \(\) => \{\s*let rows = null;\s*elements\.clear\(\);\s*if \(\(marks\.selected \|\| boarding\) && document\.body\)/);
    expect(source).toMatch(/if \(document\.body\) tellTree\(\);\s*else document\.addEventListener\("DOMContentLoaded", \(\) => tellTree\(\), \{ once: true \}\);/);
    expect(source).toMatch(/settleStandIns\(\);\s*tellTreeSoon\(\);/);
    expect(source).toMatch(/data\.type === "tree"\) \{[^}]*saidTree = "";\s*tellTree\(\);/);
  });
  it("asks a board for its tree as soon as it's ready", () => {
    expect(canvas).toMatch(/if \(data\.type === "ready"\) \{\s*inspector\.want\(\);\s*toPage\(\{ type: "tree" \}\);/);
  });
});

describe("one inspector change on several layers of a board", () => {
  // Layers that share a class share its rule: were a change kept per rule, the
  // second layer's "before" would be the first one's "after", and it would be
  // dropped as no change (written for one layer, snapping back on the others).
  it("keeps each layer's change as its own, never a shared rule's", () => {
    expect(source).toMatch(/const home = boarding \? null : at === undefined \? ruled\(element, name\) : at;/);
  });
});

describe("a preview of a stroke a layer didn't have", () => {
  // The canvas shows the rest of a stroke on a layer without one at once (board-preview
  // `style`), and it comes off with the rest of the preview when the write renders.
  it("puts a preview's styles on the layer and takes them off with it", () => {
    expect(source).toMatch(/for \(const \[name, value\] of Object\.entries\(style \?\? \{\}\)\)/);
    expect(source).toMatch(/for \(const name of previewStyles\.get\(element\) \?\? \[\]\) element\.style\.removeProperty\(name\);/);
  });
});
