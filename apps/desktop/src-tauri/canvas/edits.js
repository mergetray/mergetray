// The helper shares the page with the page's own scripts, which could change
// how it works. So the canvas checks what comes back: a page may write only in
// answer to a person's edit, once, and only the properties and values that
// edit asked for. Which rule a new value goes to is still the page's word,
// since only the page knows what's in it; undo and redo go where the edit went.
globalThis.createEdits = () => {
  const EDITS = new Set(["style", "undo", "recolor", "replay"]);
  const SIDES = [
    ["margin-top", "margin-right", "margin-bottom", "margin-left"],
    ["padding-top", "padding-right", "padding-bottom", "padding-left"],
    ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"],
  ];
  // As in helper.js: a layout change lets a box grow, and these are what shows a color.
  const LAYOUT = /^(display|flex-direction|flex-wrap|justify-|align-(items|content)|(row-|column-)?gap|grid-|padding)/;
  const GROWS = { height: "auto", width: "fit-content" };
  const COLORS = /^(color|background-color|fill|stroke|border-(top|right|bottom|left)-color)$/;
  const placeOf = (home) => home?.path && JSON.stringify([home.sheet, home.path, home.index]);

  const asked = (message, { name, value, home }) => {
    if (message.type === "undo") return value === null;
    if (message.type === "recolor") return COLORS.test(name) && (value === null || value === message.to);
    if (message.type === "replay")
      return message.changes.some(
        (each) =>
          each.name === name &&
          (value === null || value === each.value) &&
          placeOf(home) !== undefined &&
          placeOf(home) === placeOf(each.home),
      );
    const { changes } = message;
    if (Object.hasOwn(changes, name)) return value === null || value === changes[name];
    if (!Object.hasOwn(GROWS, name) || !Object.keys(changes).some((each) => LAYOUT.test(each))) return false;
    return value === null || value === GROWS[name];
  };
  /** Whether the sides it says are 0 are ones that go with `name`. */
  const zeroFits = (name, zero = []) => {
    const sides = SIDES.find((each) => each.includes(name)) ?? (name.startsWith("border-") ? ["border-image"] : []);
    return zero.every((side) => sides.includes(side));
  };
  /** One that says why it can't be written never is. */
  const fits = (message, each) =>
    Boolean(each.home?.why) || (asked(message, each) && (each.value === null || zeroFits(each.name, each.home?.zero)));

  const waiting = new Map(); // an edit's number -> what it asked for
  let made = 0;
  return {
    /** The number for a message to the page, if it's an edit. */
    /** `nodes`: on a sketch's board, the layers selected, which alone it may change. */
    ask(message, { nodes = null } = {}) {
      if (!EDITS.has(message.type)) return undefined;
      waiting.set(++made, { message: structuredClone(message), stepped: false, nodes: nodes && [...nodes] });
      return made;
    },
    /** What to write for an edit, or `null` if it isn't waiting (already
     * answered, or cleared), so nothing it sent counts as refused. Answers come
     * in order, so earlier ones are over too. */
    answer(edit, writes) {
      const message = waiting.get(edit)?.message;
      if (!message) return null;
      for (const each of waiting.keys()) if (each <= edit) waiting.delete(each);
      return writes
        .filter((each) => fits(message, each))
        .map((each) => (each.value === null && !each.home?.why ? { ...each, home: { ...each.home, zero: [] } } : each));
    },
    /** What to undo for an edit. `known` says what a rule was last asked to have,
     * which the page can't change, or `undefined` where nothing is written. */
    step(edit, changes, known) {
      const one = waiting.get(edit);
      if (!one || one.stepped) return [];
      one.stepped = true;
      return changes
        .filter(({ node, name, after, home }) => (!one.nodes || one.nodes.includes(node)) && fits(one.message, { name, value: after, home }))
        .map((each) => {
          const before = placeOf(each.home) && !each.home.why ? known(each.home, each.name) : undefined;
          return before === undefined ? each : { ...each, before };
        });
    },
    clear: () => waiting.clear(),
  };
};
