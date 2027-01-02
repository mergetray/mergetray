// The property inspector. It shows what the helper in the page reads from the
// selected element, and sends back what to change. Changes are on the page
// only: nothing here reaches the person's code, and a reload drops them.
//
// Each control names the CSS it's for. `createProperties` collects those
// names, so the helper reads exactly what's shown.
// How a layer in an auto layout frame is sized on one axis, as design tools
// say it: Fixed (a length), Hug (its contents) or Fill (the room there is).
// Along the frame's direction Fill is grow; across it, stretch.
// Several layers selected (a sketch's board): one set of properties, with
// what they share and, in `mixed`, what differs between them.
window.mergeProperties = (list) => {
  const [first, ...rest] = list;
  if (!rest.length) return first;
  const same = (read) => rest.every((each) => read(each) === read(first));
  const css = { ...first.css };
  const mixed = [];
  for (const name of Object.keys(first.css ?? {})) if (!same((each) => each.css?.[name])) mixed.push(name);
  // Texts that differ are Mixed, not missing: the Content field can still set them all.
  const texts = list.every((each) => each.text !== null);
  if (texts && !same((each) => each.text)) mixed.push("#text");
  return {
    ...first,
    css,
    mixed,
    count: list.length,
    label: `${list.length} layers`,
    tag: "",
    // A kind's own sections only when every layer is that kind.
    words: list.every((each) => each.words),
    text: same((each) => each.text) ? first.text : texts ? "" : null,
    parent: same((each) => each.parent) ? first.parent : "",
    parentDirection: same((each) => each.parentDirection) ? first.parentDirection : "",
    drawn: same((each) => each.drawn) ? first.drawn : null,
    changed: [...new Set(list.flatMap((each) => each.changed ?? []))],
  };
};

window.sizeModeOf = ({ axis, sized, grow, alignSelf, parentDirection, parentAlign }) => {
  const main = (parentDirection ?? "row").startsWith("column") ? "height" : "width";
  const size = String(sized?.[axis] ?? "auto");
  if (axis === main && Number.parseFloat(grow) > 0) return "fill";
  // Across, a layer with no size of its own stretches, unless the frame lines its layers up otherwise.
  const stretches = alignSelf === "stretch" || (alignSelf === "auto" && /^(normal|stretch)$/.test(parentAlign ?? "normal"));
  if (axis !== main && stretches && size === "auto") return "fill";
  if (size === "100%") return "fill";
  if (/^-?[\d.]+px$/.test(size)) return "fixed";
  return "hug";
};
// On a sketch, null takes the class out. On a page, null only undoes the inspector's
// own change and leaves the page's CSS, so `page` writes neutral values instead.
window.sizeModeCss = ({ axis, mode, parentDirection, size, page = false }) => {
  const main = (parentDirection ?? "row").startsWith("column") ? "height" : "width";
  const along = axis === main;
  const off = (neutral) => (page ? neutral : null);
  if (mode === "fill") return along ? { "flex-grow": "1", "flex-basis": "0%", [axis]: off("auto") } : { "align-self": "stretch", [axis]: off("auto") };
  const rest = along ? { "flex-grow": off("0"), "flex-basis": off("auto") } : { "align-self": off("auto") };
  if (mode === "hug") return { [axis]: "fit-content", ...rest };
  return { [axis]: `${Math.round(size?.[axis] ?? 0)}px`, ...rest };
};

window.createProperties = ({ ask, dragged, panel, picker, light }) => {
  // Each kind of element gets the sections that matter most to it first.
  const ORDERS = {
    box: ["Layout", "In its parent", "Position", "Appearance", "Fill", "Stroke", "Effects", "Typography", "Text color", "Element"],
    words: ["Content", "Typography", "Fill ", "Layout", "Position", "In its parent", "Appearance", "Effects", "Type details", "Fill", "Stroke", "Element"],
    last: ["Type details", "Selection colors", "Motion", "Interaction", "All CSS"],
    // A sketch's rectangle, ellipse, line, polygon or star: only what a design tool shows.
    shape: ["Shape position", "Shape layout", "Shape appearance", "Shape fill", "Shape stroke", "Shape effects", "Shape export"],
  };
  const $ = (id) => document.getElementById(id);
  const ICONS = {
    down: "M3.5 6 8 10.5 12.5 6",
    right: "M5.5 3 10.5 8 5.5 13",
    back: "M5.5 3 2.5 6l3 3M2.5 6h7a4 4 0 0 1 0 8H7",
    // Direction: two layers and a triangle pointing the way they flow.
    // Direction: two rounded squares, and an arrow along the way they flow (beneath, or beside for a column).
    row: "M3 3.5h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM10 3.5h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM2.5 12.5h11M11 10l2.5 2.5L11 15",
    column: "M3 2h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM3 9h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM12.5 2.5v11M10 11l2.5 2.5L15 11",
    rowBack: "M3 3.5h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM10 3.5h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM13.5 12.5h-11M5 10l-2.5 2.5L5 15",
    columnBack: "M3 2h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM3 9h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1zM12.5 13.5v-11M10 5l2.5-2.5L15 5",
    start: "M2.5 2.5v11M5.5 5h8M5.5 11h5",
    center: "M8 2.5v11M3.5 5h9M5 11h6",
    end: "M13.5 2.5v11M10.5 5h-8M10.500 11h-5",
    stretch: "M2.5 2.5v11M13.5 2.5v11M5 8h6",
    top: "M2.5 2.5h11M5 5.5v8M11 5.5v5",
    middle: "M2.5 8h11M5 3.5v9M11 5v6",
    bottom: "M2.5 13.5h11M5 10.5v-8M11 10.5v-5",
    textLeft: "M2.5 4h11M2.5 8h7M2.5 12h9",
    textCenter: "M2.5 4h11M4.5 8h7M3.5 12h9",
    textRight: "M2.5 4h11M6.5 8h7M4.5 12h9",
    textJustify: "M2.5 4h11M2.5 8h11M2.5 12h11",
    turn: "M3 13V3M3 13h10M3 7a6 6 0 0 1 6 6",
    flipX: "M8 2v12M5.500 4.500v7L2 11.500zM10.500 4.500v7l3.500 0z",
    flipY: "M2 8h12M4.500 5.500h7L11.500 2zM4.500 10.500h7l0 3.500z",
    corner: "M3 13V7a4 4 0 0 1 4-4h6",
    lineHeight: "M3 2.5h10M3 13.5h10M5.500 11 8 5l2.500 6M6.300 9.200h3.400",
    letterSpacing: "M2.5 3v10M13.5 3v10M5.750 11 8 5l2.250 6M6.500 9.200h3",
    italic: "M7 3h4M5 13h4M9 3 7 13",
    up: "M3 2.5h10M8 13.5V5.500M5 8.500l3-3 3 3",
    between: "M3 8h10M8 1.500v4M6.250 4 8 5.750 9.750 4M8 14.500v-4M6.250 12 8 10.250 9.750 12",
    toDown: "M3 13.5h10M8 2.5v8M5 7.500l3 3 3-3",
    hug: "M3 3v10M5.500 8h8M10.500 5l3 3-3 3",
    fill: "M2.5 3v10M13.5 3v10M4.500 8h7M6.500 6l-2 2 2 2M9.500 6l2 2-2 2",
    wrapped: "M2.5 3v10M13.5 3v10M5 5.500h6M5 8h6M5 10.500h3.500",
    fixed: "M3 3h10v10H3zM5.500 6h5M5.500 8.250h5M5.500 10.500h3",
    rows: "M3 4.5h10M3 11.5h10M8 6.500v3",
    // Four values that are usually one: all of them, and each apart.
    padding: "M2.5 2.5h11v11h-11zM5.5 5.5h5v5h-5z",
    margin: "M5.5 5.5h5v5h-5zM2.5 4.5v-2h2M11.5 2.5h2v2M13.5 11.5v2h-2M4.5 13.5h-2v-2",
    inset: "M5.5 5.5h5v5h-5zM8 1.5v2.5M8 12v2.5M1.5 8h2.5M12 8h2.5",
    strokeWidth: "M2.5 3.5h11M2.5 8h11M2.5 12.5h11",
    apart: "M2.5 5.5v-3h3M10.5 2.5h3v3M13.5 10.5v3h-3M5.5 13.5h-3v-3",
    check: "M3.5 8.5 6.5 11.5 12.5 4.5",
    lineSolid: "M2 8h12",
    lineDashed: "M2 8h3M6.5 8h3M11 8h3",
    lineDotted: "M2.5 8h1M6 8h1M9.5 8h1M13 8h.5",
    cornerTopLeft: "M3.5 13V7.5a4 4 0 0 1 4-4H13",
    cornerTopRight: "M3 3.5h5.5a4 4 0 0 1 4 4V13",
    cornerBottomRight: "M12.5 3v5.5a4 4 0 0 1-4 4H3",
    cornerBottomLeft: "M13 12.5H7.5a4 4 0 0 1-4-4V3",
    columns: "M4.5 3v10M11.500 3v10M6.500 8h3",
    rotate90: "M12.5 8a4.5 4.5 0 1 1-1.32-3.18M12.5 2.5v3h-3",
    lock: "M4.5 7.5h7v6h-7zM6 7.5V5.5a2 2 0 0 1 4 0v2",
    eye: "M1.5 8s2.5-4.5 6.5-4.5 6.5 4.5 6.5 4.5-2.5 4.5-6.5 4.5S1.5 8 1.5 8zM8 6.25a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5z",
    eyeOff: "M1.5 8s2.5-4.5 6.5-4.5 6.5 4.5 6.5 4.5-2.5 4.5-6.5 4.5S1.5 8 1.5 8zM2.5 13.5l11-11",
    plus: "M8 3v10M3 8h10",
    // How a size is set: a bar with ticks (Fixed), arrows in (Hug), arrows out (Fill), an arrow to a bar (min, max).
    sizeFixed: "M2.5 8h11M2.5 5.5v5M13.5 5.5v5M8 6.75v2.5",
    sizeHug: "M1.5 8h4.5M4 5.5 6.5 8 4 10.5M14.5 8H10M12 5.5 9.5 8l2.5 2.5M8 4v8",
    sizeFill: "M6 8H1.5M4 5.5 1.5 8 4 10.5M10 8h4.5M12 5.5l2.5 2.5-2.5 2.5",
    sizeMin: "M3 4v8M13.5 8H4.5M7 5.5 4.5 8 7 10.5",
    sizeMax: "M13 4v8M2.5 8h9M9 5.5l2.5 2.5L9 10.5",
    more: "M3.25 8a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0zM7.25 8a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0zM11.25 8a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0z",
    dropper: "M10.5 2.75a1.77 1.77 0 0 1 2.5 2.5l-1.25 1.25.5.5-1 1-.5-.5-5.25 5.25H3.25v-2.25L8.5 5.25 8 4.75l1-1 .5.5z",
    minus: "M3 8h10",
  };
  const svg = (name) => {
    const made = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    made.setAttribute("viewBox", "0 0 16 16");
    made.setAttribute("aria-hidden", "true");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", ICONS[name]);
    made.append(path);
    return made;
  };
  const make = (tag, className = "", ...inside) => {
    const made = document.createElement(tag);
    if (className) made.className = className;
    made.append(...inside);
    return made;
  };
  const button = (className, title, ...inside) => {
    const made = make("button", className, ...inside);
    made.type = "button";
    if (title) {
      made.title = title;
      made.setAttribute("aria-label", title);
    }
    return made;
  };

  let data = null; // what the helper last read
  const controls = []; // { props, update, element }
  const sections = []; // { element, when, props }
  let collecting = null; // the section being built, for its controls' props

  /* Values */
  const round = (number) => String(Math.round(number * 100) / 100);
  const number = (text) => /^\s*(-?\d*\.?\d+)\s*([a-z%]*)\s*$/i.exec(text);
  // "12px" is shown as 12; other units stay.
  const tidy = (value) => {
    const parts = number(value);
    return parts ? round(Number(parts[1])) + (parts[2] === "px" ? "" : parts[2]) : value;
  };
  const brush = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const known = new Map();
  /** Any CSS color as [red, green, blue, alpha], drawn to find out. */
  function rgba(color) {
    if (!known.has(color)) {
      brush.clearRect(0, 0, 1, 1);
      brush.fillStyle = "#000";
      brush.fillStyle = color;
      brush.fillRect(0, 0, 1, 1);
      const [red, green, blue, alpha] = brush.getImageData(0, 0, 1, 1).data;
      const exact = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/.exec(color);
      if (known.size > 500) known.clear();
      known.set(
        color,
        exact ? [1, 2, 3].map((at) => Number(exact[at])).concat(Number(exact[4] ?? 1)) : [red, green, blue, alpha / 255],
      );
    }
    return known.get(color);
  }
  const hex = (parts) =>
    parts.slice(0, 3).map((part) => Math.round(part).toString(16).padStart(2, "0")).join("").toUpperCase();
  const colorOf = ([red, green, blue, alpha]) =>
    alpha >= 1 ? `#${hex([red, green, blue])}` : `rgba(${[red, green, blue].map(Math.round).join(", ")}, ${round(alpha)})`;
  /** Splits at commas or spaces that aren't inside brackets. */
  function split(value, at) {
    const parts = [""];
    let depth = 0;
    for (const letter of value) {
      if (letter === "(") depth++;
      if (letter === ")") depth--;
      if (depth === 0 && letter === at) parts.push("");
      else parts[parts.length - 1] += letter;
    }
    return parts.map((part) => part.trim()).filter(Boolean);
  }

  const send = (changes, typed = false) => data && ask({ type: "style", id: data.id, changes, typed });
  const valid = (changes) =>
    Object.entries(changes).every(([name, value]) => /^[@#]/.test(name) || value === null || value === "" || CSS.supports(name, value));

  /* Building blocks */
  /**
   * A control whose value differs between the selected layers says "Mixed",
   * and stays as it is until someone sets it: then it's set on every one.
   */
  function showMixed(element, mixed) {
    element.classList.toggle("mixed", mixed);
    for (const input of element.querySelectorAll("input, textarea")) {
      if (mixed) {
        // The hint its update just gave it, for when it isn't mixed any more.
        if (input.placeholder !== "Mixed") input.dataset.hint = input.placeholder;
        if (document.activeElement !== input) input.value = "";
        input.placeholder = "Mixed";
        input.dataset.mixed = "1";
      } else if (input.dataset.mixed) {
        // An update that sets its own hint has; one that doesn't gets the saved one back.
        if (input.placeholder === "Mixed") input.placeholder = input.dataset.hint ?? "";
        delete input.dataset.mixed;
      }
    }
    for (const select of element.querySelectorAll("select")) {
      let option = select.querySelector("option[data-mixed]");
      if (mixed && !option) {
        option = make("option", "", "Mixed");
        option.value = "";
        option.dataset.mixed = "";
        option.disabled = true;
        select.prepend(option);
      }
      if (mixed && document.activeElement !== select) select.value = "";
      if (!mixed) option?.remove();
    }
    if (mixed) for (const button of element.querySelectorAll(".choice button")) button.setAttribute("aria-pressed", "false");
    element.querySelector(".swatch")?.style.setProperty("--color", mixed ? "transparent" : element.querySelector(".swatch").style.getPropertyValue("--color"));
  }
  /** Selects the whole value on the way in, so typing replaces it. */
  function selects(input) {
    let entering = false;
    input.addEventListener("focus", () => input.select());
    input.addEventListener("pointerdown", () => (entering = document.activeElement !== input));
    // After the click, the web view puts the cursor where the mouse is. Select
    // again, unless the person dragged over part of it.
    input.addEventListener("click", () => {
      if (!entering) return;
      entering = false;
      setTimeout(() => {
        if (document.activeElement === input && input.selectionStart === input.selectionEnd) input.select();
      });
    });
  }
  function control(props, inside, update, name) {
    const element = make("div", "control");
    if (name) element.append(make("span", "name", name));
    element.append(inside);
    const made = { props, element, update };
    controls.push(made);
    collecting?.push(...props);
    if (inside.classList.contains("field")) {
      const back = button("back", "Put it back", svg("back"));
      back.addEventListener("click", () => send(Object.fromEntries(props.map((prop) => [prop, null]))));
      inside.append(back);
    }
    return element;
  }
  /** A box to type in. `write` turns the text into { property: value }. */
  function typed(props, { read, write, pre, name, title, step = 0, tall = false, hint = "", list, presets, listed = false, preview, low = -Infinity, high = Infinity, clears = !/^[@#]/.test(props[0]) }) {
    const input = make(tall ? "textarea" : "input");
    input.setAttribute("aria-label", title ?? name ?? props[0]);
    input.spellcheck = false;
    input.autocomplete = "off";
    if (hint) input.placeholder = hint;
    if (list) input.setAttribute("list", list);
    const field = make("div", `field${tall ? " tall" : ""}`);
    if (title) field.title = title;
    const handle = pre && make("span", `pre${step ? " slides" : ""}${!(pre in ICONS) && pre.length > 1 ? " words" : ""}`, pre in ICONS ? svg(pre) : pre);
    if (handle) field.append(handle);
    field.append(input);
    if (presets && listed) {
      // Its usual values in a list drawn like the panel; see openList.
      const open = button("presets-button", `${title ?? name}: usual values`, svg("down"));
      open.setAttribute("aria-haspopup", "listbox");
      open.setAttribute("aria-expanded", "false");
      open.addEventListener("click", () =>
        openList(open, typeof presets === "function" ? presets() : presets, input.value || input.placeholder, (value) => put(value), preview),
      );
      field.append(open);
    } else if (presets) {
      const menu = make("select", "presets", ...presets.map((each) => {
        const [value, label] = [each].flat();
        return Object.assign(make("option", "", label ?? value), { value });
      }));
      menu.setAttribute("aria-label", `${title ?? name}: usual values`);
      menu.addEventListener("change", () => put(menu.value));
      const down = svg("down");
      down.setAttribute("class", "down");
      // Nothing in it is chosen, so picking the same one again still counts.
      controls.push({ props: [], element: null, update: () => (menu.selectedIndex = -1) });
      field.append(menu, down);
    }
    let shown = "";
    let putAt = -Infinity;
    const show = (text) => {
      shown = text;
      if (input.value !== text) input.value = text;
    };
    const put = (text) => {
      // Left empty while it says "Mixed": nothing was set.
      if (input.dataset.mixed && !text.trim()) return;
      // Nothing in it takes the value out of the code.
      const none = clears && !text.trim();
      const changes = none ? Object.fromEntries(props.map((prop) => [prop, ""])) : write(text.trim());
      if (!changes || !valid(changes)) {
        field.classList.remove("wrong");
        void field.offsetWidth; // starts the shake again
        field.classList.add("wrong");
        setTimeout(() => field.classList.remove("wrong"), 600);
        show(shown);
        return;
      }
      show(text);
      putAt = performance.now();
      send(changes, true);
    };
    const nudge = (from, by) => {
      // An angle is shown in degrees, as `90°`.
      const degrees = /°\s*$/.test(from);
      const parts = number(from.replace(/°\s*$/, "")) ?? (step ? ["", "0", ""] : null);
      if (!parts) return null;
      return round(Math.min(high, Math.max(low, Number(parts[1]) + by))) + (degrees ? "°" : parts[2]);
    };
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !(tall && event.shiftKey)) {
        event.preventDefault();
        if (input.value !== shown) put(input.value);
        input.select();
      } else if (event.key === "Escape") {
        show(shown);
        input.blur();
      } else if (
        (event.key === "Backspace" || event.key === "Delete") && clears && !tall &&
        input.value && input.selectionStart === 0 && input.selectionEnd === input.value.length
      ) {
        event.preventDefault();
        input.value = "";
        if (shown) put("");
      } else if (step && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
        const size = step * (event.shiftKey ? 10 : event.altKey ? 0.1 : 1);
        const next = nudge(input.value || input.placeholder, event.key === "ArrowUp" ? size : -size);
        event.preventDefault();
        if (next === null) return;
        put(next);
        input.select();
      }
    });
    if (!tall) selects(input); // in longer text, a click places the cursor
    input.addEventListener("blur", () => input.value !== shown && put(input.value));
    if (step) {
      // Drag sideways to change it: from the letter, or the number itself.
      for (const grip of handle ? [handle] : [input])
        grip.addEventListener("pointerdown", (event) => {
          if (event.button !== 0 || document.activeElement === input) return;
          const from = input.value || input.placeholder;
          if (grip === handle) event.preventDefault();
          dragged(event, grip, {
            start: () => {
              input.blur();
              document.body.classList.add("sliding");
            },
            move: (x) => {
              const next = nudge(from, Math.round(x / 2) * step);
              if (next !== null && next !== input.value) put(next);
            },
            end: (moved) => {
              document.body.classList.remove("sliding");
              if (!moved && grip === handle) input.focus();
            },
          });
        });
    }
    return control(
      props,
      field,
      () => {
        const text = read(data.css) ?? "";
        // What nothing sets is only shown as what it comes to.
        const set = !clears || props.some((prop) => data.set.includes(prop));
        input.placeholder = set ? hint : text;
        const next = set ? text : "";
        if (document.activeElement !== input) show(next);
        else if (input.value === shown && next !== shown && performance.now() - putAt > 500) {
          // In it, but nothing typed yet: Tab got here before the change did.
          const all = input.selectionStart === 0 && input.selectionEnd === input.value.length;
          show(next);
          if (all) input.select();
        }
        field.classList.toggle("auto", props.length === 1 && data.auto.includes(props[0]));
      },
      name,
    );
  }
  /** A length or a number. A bare number gets `unit`. */
  function num(props, { unit = "px", step = 1, ...rest } = {}) {
    const all = [props].flat();
    return typed(all, {
      step,
      read: (css) => {
        const values = new Set(all.map((prop) => tidy(css[prop])));
        return values.size > 1 ? "Mixed" : [...values][0];
      },
      write: (text) => {
        const value = number(text) && !number(text)[2] ? `${Number(text)}${unit}` : text;
        return Object.fromEntries(all.map((prop) => [prop, value]));
      },
      ...rest,
    });
  }
  const text = (prop, rest = {}) =>
    typed([prop], { read: (css) => css[prop], write: (value) => ({ [prop]: value }), ...rest });
  function pick(prop, options, { name, title, read = (css) => css[prop], write = (value) => ({ [prop]: value }) } = {}) {
    const select = make("select");
    select.setAttribute("aria-label", title ?? name ?? prop);
    const field = make("div", "field", select);
    const down = svg("down");
    down.setAttribute("class", "down");
    field.append(down);
    const add = (value, label = value) => {
      const option = make("option", "", label);
      option.value = value;
      select.append(option);
    };
    for (const option of options) add(...[option].flat());
    select.addEventListener("change", () => send(write(select.value)));
    return control(
      [prop],
      field,
      () => {
        const value = read(data.css) ?? "";
        if (![...select.options].some((option) => option.value === value)) add(value);
        if (document.activeElement !== select || select.value !== value) select.value = value;
      },
      name,
    );
  }
  /** Buttons side by side, for a few answers. Each is [value, label or icon, title]. */
  function choose(prop, options, { name, read = (css) => css[prop], write = (value) => ({ [prop]: value }) } = {}) {
    const group = make("div", "choice");
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", name ?? prop);
    for (const [value, face, title] of options) {
      const made = button("", title ?? face, face in ICONS ? svg(face) : face);
      made.dataset.value = value;
      made.addEventListener("click", () => send(write(value)));
      group.append(made);
    }
    return control(
      [prop],
      group,
      () => {
        const value = read(data.css);
        for (const made of group.children) made.setAttribute("aria-pressed", String(made.dataset.value === value));
      },
      name,
    );
  }
  const line = (...inside) => make("div", "line", ...inside);
  /** Shows something only for elements it applies to. */
  function only(when, element) {
    controls.push({ props: [], element: null, update: () => (element.hidden = !when(data)) });
    return element;
  }

  /*
   * A short list to choose from, drawn like the fields around it rather than
   * the system's menu: one at a time, closed by a choice, Escape, a click
   * elsewhere, scrolling, or another element selected. `preview` styles each
   * option, such as a weight in that weight. The list has the focus while
   * it's open, and names the option the arrow keys are on
   * (aria-activedescendant).
   */
  const listbox = make("div", "listbox");
  listbox.id = "property-list";
  listbox.tabIndex = -1;
  listbox.setAttribute("role", "listbox");
  listbox.hidden = true;
  panel.ownerDocument.body.append(listbox);
  let listing = null; // { from, choose, items, active } while it's open
  function closeList(refocus = false) {
    if (!listing) return;
    const { from } = listing;
    listing = null;
    listbox.hidden = true;
    listbox.removeAttribute("aria-activedescendant");
    from.setAttribute("aria-expanded", "false");
    if (refocus) from.focus();
    else if (listbox.contains(document.activeElement)) listbox.blur();
  }
  function lightItem(at) {
    listing.active = at;
    [...listbox.children].forEach((each, index) => each.classList.toggle("active", index === at));
    const item = listbox.children[at];
    if (item) listbox.setAttribute("aria-activedescendant", item.id);
    item?.scrollIntoView({ block: "nearest" });
  }
  function openList(from, options, current, choose, preview) {
    if (listing?.from === from) return closeList();
    closeList();
    const items = options.map((option) => {
      const [value, label] = [option].flat();
      return { value, label: label ?? value };
    });
    listbox.replaceChildren(
      ...items.map(({ value, label }, at) => {
        const words = make("span", "label", label);
        if (preview) Object.assign(words.style, preview(value));
        const item = make("div", "option", words, svg("check"));
        item.id = `${listbox.id}-${at}`;
        item.setAttribute("role", "option");
        item.setAttribute("aria-selected", String(value === current));
        item.addEventListener("pointermove", () => lightItem(at));
        item.addEventListener("click", () => {
          choose(value);
          closeList(true);
        });
        return item;
      }),
    );
    listing = { from, choose, items, active: -1 };
    from.setAttribute("aria-expanded", "true");
    from.setAttribute("aria-controls", listbox.id);
    listbox.style.maxHeight = "";
    listbox.hidden = false;
    // Under the field it's for, or over it where it only fits there. Where it
    // fits on neither side, on the roomier one, as tall as there's room for,
    // scrolling, so every option can be reached.
    const box = (from.closest(".field") ?? from).getBoundingClientRect();
    const [GAP, EDGE] = [4, 8];
    const below = innerHeight - box.bottom - GAP - EDGE;
    const above = box.top - GAP - EDGE;
    let tall = listbox.offsetHeight;
    const under = tall <= below || (tall > above && below >= above);
    if (tall > below && tall > above) {
      listbox.style.maxHeight = `${Math.max(0, Math.floor(under ? below : above))}px`;
      tall = listbox.offsetHeight;
    }
    listbox.style.left = `${Math.round(box.left)}px`;
    listbox.style.minWidth = `${Math.round(box.width)}px`;
    listbox.style.top = `${Math.round(under ? box.bottom + GAP : Math.max(EDGE, box.top - GAP - tall))}px`;
    lightItem(Math.max(0, items.findIndex(({ value }) => value === current)));
    listbox.focus({ preventScroll: true });
  }
  /** Keys for the open list, wherever the focus is: a click doesn't focus a button everywhere. */
  function listKeys(event) {
    if (!listing) return false;
    const { items, active } = listing;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      lightItem(Math.min(items.length - 1, Math.max(0, active + (event.key === "ArrowDown" ? 1 : -1))));
    } else if (event.key === "Enter") {
      const item = items[active];
      if (item) listing.choose(item.value);
      closeList(true);
    } else if (event.key === "Escape" || event.key === "Tab") {
      // Back on the field it's for, so Tab goes on from there.
      closeList(true);
      if (event.key === "Tab") return false;
    } else return false;
    event.preventDefault();
    return true;
  }
  panel.ownerDocument.addEventListener("keydown", (event) => {
    if (listKeys(event)) event.stopPropagation();
  }, true);
  panel.ownerDocument.addEventListener("pointerdown", (event) => {
    if (listing && !listbox.contains(event.target) && !listing.from.contains(event.target)) closeList();
  }, true);
  $("sections").addEventListener("scroll", () => closeList(listbox.contains(document.activeElement)), { passive: true });
  addEventListener("resize", () => closeList(listbox.contains(document.activeElement)));
  /** A choice from a list, as a field: what it is now, and the list under it. */
  function menuPick(prop, options, { name, title, read = (css) => css[prop], write = (value) => ({ [prop]: value }), preview } = {}) {
    const shown = make("span", "label");
    const down = svg("down");
    down.setAttribute("class", "down");
    const trigger = button("menu-button", "", shown, down);
    trigger.setAttribute("aria-haspopup", "listbox");
    trigger.setAttribute("aria-expanded", "false");
    trigger.setAttribute("aria-label", title ?? name ?? prop);
    const labelOf = (value) => [options.find((each) => [each].flat()[0] === value) ?? value].flat()[1] ?? value;
    const open = () => openList(trigger, options, read(data.css), (value) => send(write(value)), preview);
    trigger.addEventListener("click", open);
    trigger.addEventListener("keydown", (event) => {
      if (!listing && ["ArrowDown", "ArrowUp", " "].includes(event.key)) {
        event.preventDefault();
        open();
      }
    });
    return control([prop], make("div", "field", trigger), () => (shown.textContent = labelOf(read(data.css) ?? "")), name);
  }

  /*
   * Four values that are usually one: padding, margin, corner radius, stroke
   * width, insets. One field sets all four and says Mixed when they differ;
   * the button beside it gives each its own field. It opens that way by
   * itself when they differ, until the person says otherwise.
   */
  const SIDES = { top: "T", right: "R", bottom: "B", left: "L" };
  const CORNERS = ["cornerTopLeft", "cornerTopRight", "cornerBottomRight", "cornerBottomLeft"];
  const CORNER_NAMES = ["Top left", "Top right", "Bottom right", "Bottom left"];
  const apartChosen = new Map(); // by the first property: whether the person split it
  function fourWay(props, { name, icon, corners = false, low = -Infinity, spacing, write }) {
    const key = props[0];
    const label = (at) => (corners ? CORNER_NAMES[at] : Object.keys(SIDES)[at].replace(/^./, (first) => first.toUpperCase()));
    const marked = (element, side) => {
      if (spacing) Object.assign(element.dataset, { spacing, ...(side === null ? {} : { side: String(side) }) });
      return element;
    };
    const all = marked(num(props, { pre: icon, title: `${name}, every ${corners ? "corner" : "side"}`, low, ...(write ? { write: (text) => write(text, props) } : {}) }), null);
    const each = props.map((prop, at) =>
      marked(num(prop, {
        pre: corners ? CORNERS[at] : Object.values(SIDES)[at],
        title: `${name}, ${label(at).toLowerCase()}`,
        low,
        ...(write ? { write: (text) => write(text, [prop]) } : {}),
      }), at),
    );
    const grid = make("div", "sides-each", ...each);
    const toggle = button("split", `Set each ${corners ? "corner" : "side"}`, svg("apart"));
    const holder = make("div", corners ? "sides corners" : "sides", all, grid, toggle);
    const draw = () => {
      const mixed = new Set(props.map((prop) => tidy(data.css[prop]))).size > 1;
      const apart = apartChosen.get(key) ?? mixed;
      holder.classList.toggle("apart", apart);
      toggle.setAttribute("aria-pressed", String(apart));
      toggle.title = apart ? `Set every ${corners ? "corner" : "side"} at once` : `Set each ${corners ? "corner" : "side"}`;
      toggle.setAttribute("aria-label", toggle.title);
    };
    toggle.addEventListener("click", () => {
      apartChosen.set(key, !holder.classList.contains("apart"));
      draw();
    });
    return control([], holder, draw, name);
  }

  /* Colors */
  let picking = null; // { put, turn } while the picker is open
  let hsv = [0, 0, 0, 1];
  let turns = 0;
  const toHsv = ([red, green, blue, alpha]) => {
    const [r, g, b] = [red / 255, green / 255, blue / 255];
    const most = Math.max(r, g, b);
    const range = most - Math.min(r, g, b);
    const hue = !range ? hsv[0] : most === r ? ((g - b) / range + 6) % 6 : most === g ? (b - r) / range + 2 : (r - g) / range + 4;
    return [range ? hue * 60 : hue, most ? range / most : 0, most, alpha];
  };
  const fromHsv = ([hue, saturation, value, alpha]) => {
    const part = (at) => {
      const k = (at + hue / 60) % 6;
      return 255 * (value - value * saturation * Math.max(0, Math.min(k, 4 - k, 1)));
    };
    return [part(5), part(3), part(1), alpha];
  };
  function drawPicker() {
    const [hue, saturation, value, alpha] = hsv;
    const parts = fromHsv(hsv);
    $("plane").style.setProperty("--hue", hue);
    $("plane").firstElementChild.style.cssText =
      `left: ${saturation * 100}%; top: ${(1 - value) * 100}%; background: #${hex(parts)}`;
    $("hue").firstElementChild.style.left = `${(hue / 360) * 100}%`;
    $("hue").setAttribute("aria-valuenow", String(Math.round(hue)));
    $("alpha").style.setProperty("--solid", `#${hex(parts)}`);
    $("alpha").firstElementChild.style.left = `${alpha * 100}%`;
    $("alpha").setAttribute("aria-valuenow", String(Math.round(alpha * 100)));
  }
  function picked(next) {
    hsv = next;
    drawPicker();
    picking?.put(colorOf(fromHsv(hsv)));
  }
  const within = (at) => Math.min(1, Math.max(0, at));
  const follow = (element, move) =>
    element.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      element.setPointerCapture(event.pointerId);
      const at = ({ clientX, clientY }) => {
        const box = element.getBoundingClientRect();
        move(within((clientX - box.left) / box.width), within((clientY - box.top) / box.height));
      };
      at(event);
      element.addEventListener("pointermove", at);
      for (const end of ["pointerup", "pointercancel"])
        element.addEventListener(end, () => element.removeEventListener("pointermove", at), { once: true });
    });
  // A color that was see-through becomes solid when one is picked.
  const solid = () => hsv[3] || 1;
  follow($("plane"), (x, y) => picked([hsv[0], x, 1 - y, solid()]));
  follow($("hue"), (x) => picked([Math.min(359.9, x * 360), hsv[1], hsv[2], solid()]));
  follow($("alpha"), (x) => picked([hsv[0], hsv[1], hsv[2], Math.round(x * 100) / 100]));
  picker.addEventListener("keydown", (event) => {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[event.key];
    if (event.key === "Escape") {
      closePicker(true);
    } else if (by) {
      event.preventDefault();
      const [x, y] = by.map((each) => each * (event.shiftKey ? 10 : 1));
      const [hue, saturation, value, alpha] = hsv;
      if (event.target.id === "plane") picked([hue, within(saturation + x / 100), within(value + y / 100), solid()]);
      if (event.target.id === "hue") picked([Math.min(359.9, Math.max(0, hue + x + y)), saturation, value, solid()]);
      if (event.target.id === "alpha") picked([hue, saturation, value, within(alpha + (x + y) / 100)]);
    } else if (event.metaKey || event.ctrlKey) return;
    event.stopPropagation(); // not one of the canvas's shortcuts
  });
  function closePicker(back = false) {
    if (picker.hidden) return;
    picker.hidden = true;
    if (back) picking?.from.focus();
    picking = null;
  }
  function openPicker(from, color, put) {
    if (picking?.from === from) return closePicker();
    picking = { from, put };
    hsv = toHsv(rgba(color));
    $("used").replaceChildren(
      ...(data?.colors ?? []).slice(0, 18).map(({ color: used }) => {
        const swatch = button("swatch", `#${hex(rgba(used))}`);
        swatch.style.setProperty("--color", used);
        swatch.addEventListener("click", () => picked(toHsv(rgba(used))));
        return swatch;
      }),
    );
    picker.hidden = false;
    drawPicker();
    const at = from.getBoundingClientRect();
    const beside = panel.getBoundingClientRect().left - picker.offsetWidth - 8;
    picker.style.left = `${Math.max(12, beside)}px`;
    picker.style.top = `${Math.max(12, Math.min(at.top - 40, innerHeight - picker.offsetHeight - 12))}px`;
    $("plane").focus({ preventScroll: true });
  }
  addEventListener(
    "pointerdown",
    ({ target }) => {
      if (!picker.contains(target) && !picking?.from.contains(target)) closePicker();
    },
    true,
  );
  /*
   * The eyedropper (eyedropper.js): a color from anywhere in the canvas. Its button sits left
   * of the hue and opacity sliders; I does the same while the picker's open, and with a
   * sketch's layer selected it colors that layer (eyedrop).
   */
  const dropper = button("dropper", "Pick a color from the screen (I)", svg("dropper"));
  const dropFailed = make("p", "dropper-failed");
  dropFailed.setAttribute("role", "alert");
  dropFailed.hidden = true;
  {
    const hue = picker.querySelector("#hue");
    const alpha = picker.querySelector("#alpha");
    if (hue && alpha) {
      const bars = make("div", "picker-bars");
      hue.before(make("div", "picker-slides", dropper, bars));
      bars.append(hue, alpha);
    }
    picker.append(dropFailed);
  }
  let dropping = false;
  /**
   * Picks a color and hands it to `put`; nothing when it's called off. The picker stays out of
   * the snapshot. When the screen can't be read, the open picker says why; with no picker open
   * it throws, for the caller to show.
   */
  async function dropColor(put) {
    const eyedropper = window.mergetrayEyedropper;
    if (!eyedropper || dropping) return null;
    const inPicker = !picker.hidden;
    dropping = true;
    dropFailed.hidden = true;
    picker.style.visibility = "hidden";
    try {
      const color = await eyedropper.pick();
      if (color) put(color);
      return color;
    } catch (caught) {
      if (!inPicker) throw caught;
      // Why the screen couldn't be read (the app's own words), where the picker is.
      dropFailed.textContent = caught instanceof Error ? caught.message : String(caught);
      dropFailed.hidden = false;
      return null;
    } finally {
      picker.style.visibility = "";
      dropping = false;
    }
  }
  const intoPicker = (color) => picked(toHsv(rgba(color)));
  dropper.addEventListener("click", () => picking && dropColor(intoPicker));
  const typingIn = (target) => Boolean(target?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=false])"));
  addEventListener(
    "keydown",
    (event) => {
      if (event.key.toLowerCase() !== "i" || event.metaKey || event.ctrlKey || event.altKey || !picking || picker.hidden || typingIn(event.target)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      dropColor(intoPicker);
    },
    true,
  );
  /** I on a sketch: into the open picker's field, or the selected layer's own color. */
  function eyedrop() {
    if (picking && !picker.hidden) return dropColor(intoPicker);
    if (!data || data.drawn === undefined) return Promise.resolve(null);
    return dropColor((color) => {
      if (isShape(data)) {
        if (data.drawn === "line") return send({ stroke: color });
        const list = readFills();
        if (list.length) list[0] = color;
        else list.push(color);
        return writeFills(list);
      }
      send(data.words ? { color } : { "background-color": color });
    });
  }

  /** A swatch that opens the picker, the hex value, and how solid it is. */
  function colorField(get, put) {
    const swatch = button("swatch", "Pick a color");
    const code = make("input");
    const alpha = make("input", "alpha");
    code.setAttribute("aria-label", "Color");
    alpha.setAttribute("aria-label", "Opacity");
    const field = make("div", "field", swatch, code, alpha);
    let shown = ["", ""];
    swatch.addEventListener("click", () => {
      const turn = ++turns;
      openPicker(swatch, get(), (color) => put(color, turn));
    });
    const typedIn = () => {
      if (code.value === shown[0] && alpha.value === shown[1]) return;
      if (code.dataset.mixed && !code.value.trim()) return;
      const bare = code.value.trim();
      const color = /^([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.test(bare) ? `#${bare}` : bare;
      if (CSS.supports("color", color) || bare === "None") {
        const parts = [...rgba(bare === "None" ? "transparent" : color)];
        const share = Number.parseFloat(alpha.value);
        if (alpha.value !== shown[1] && Number.isFinite(share)) parts[3] = within(share / 100);
        else if (code.value !== shown[0] && parts[3] === 1 && shown[0] !== "None") parts[3] = Number.parseFloat(shown[1]) / 100;
        put(colorOf(parts), ++turns);
      } else {
        field.classList.add("wrong");
        setTimeout(() => field.classList.remove("wrong"), 600);
      }
      shown = [code.value, alpha.value];
      field.show(true);
    };
    for (const input of [code, alpha]) {
      input.spellcheck = false;
      selects(input);
      input.addEventListener("blur", typedIn);
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter") typedIn();
        else if (event.key === "Escape") {
          [code.value, alpha.value] = shown;
          input.blur();
        } else if (input === alpha && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
          event.preventDefault();
          const by = (event.shiftKey ? 10 : 1) * (event.key === "ArrowUp" ? 1 : -1);
          alpha.value = `${Math.round(100 * within((Number.parseFloat(alpha.value) + by) / 100))}%`;
          typedIn();
        }
      });
    }
    field.show = (force = false) => {
      const color = get();
      swatch.style.setProperty("--color", color);
      if (!force && field.contains(document.activeElement) && document.activeElement !== swatch) return;
      const parts = rgba(color);
      shown = [parts[3] === 0 ? "None" : hex(parts), `${Math.round(parts[3] * 100)}%`];
      [code.value, alpha.value] = shown;
    };
    return field;
  }
  function tint(prop, name) {
    const field = colorField(
      () => data.css[prop],
      (color) => send({ [prop]: color }),
    );
    return control([prop], field, () => field.show(), name);
  }

  /*
   * A sketch layer's W and H (frames and shapes): the size in pixels, and how it's set as a word
   * at the end of the field (Fixed, Hug, Fill). The word opens a menu of the ways, with min and
   * max to add; a number typed in makes it Fixed. The classes are those sizeModeCss has always
   * written in a Flex frame (grow, self-stretch, w-fit, w-[…px]), and w-fit or w-[…px] elsewhere.
   */
  const sizedLayer = (each) => each.drawn !== undefined && each.drawn !== "text" && !each.words;
  const flexParent = (each) => /flex$/.test(each.parent ?? "") && Boolean(each.parentDirection);
  // Fixed, Hug and Fill mean something in a Flex frame, and for a Flex frame's own size (it can
  // hug what's in it anywhere). On the board or in a free frame a size is only its pixels.
  const sizedByMode = (each) => flexParent(each) || (each.drawn === "frame" && /flex$/.test(each.css?.display ?? ""));
  // Whether each layer keeps its shape as its size changes, for as long as the canvas is open.
  const ratioLocked = new Map();
  const limitsAsked = new Set(); // `${layer} ${min-width…}`: a min or max row asked for
  const WORDS = { width: "width", height: "height" };
  const MODES = { fixed: "Fixed", hug: "Hug", fill: "Fill", mixed: "Mixed" };
  function sizeModeNow(axis) {
    if (data.mixed?.includes(axis)) return "mixed";
    if (flexParent(data))
      return window.sizeModeOf({ axis, sized: data.sized, grow: data.css["flex-grow"], alignSelf: data.css["align-self"], parentDirection: data.parentDirection, parentAlign: data.parentAlign });
    const size = String(data.sized?.[axis] ?? "auto");
    if (size === "100%") return "fill";
    return /^-?[\d.]+px$/.test(size) ? "fixed" : "hug";
  }
  /** The CSS for sizing `axis` as `mode`, Fixed at `size` (the layer's own size unless given). */
  function sizeModeChanges(axis, mode, size = data.size) {
    if (flexParent(data)) return window.sizeModeCss({ axis, mode, parentDirection: data.parentDirection, size, page: false });
    if (mode === "hug") return { [axis]: "fit-content" };
    if (mode === "fill") return { [axis]: "100%" };
    return { [axis]: `${Math.round(size?.[axis] ?? 0)}px` };
  }
  const shownLimit = (each, prop) => {
    const value = each.css?.[prop];
    return limitsAsked.has(`${each.id} ${prop}`) || (Boolean(value) && !["none", "auto", "0px", "0"].includes(value));
  };
  /* The menu of ways to size a side: one at a time, closed by a choice, Escape or a click elsewhere. */
  let sizeMenu = null;
  function closeSizeMenu() {
    if (sizeMenu) sizeMenu.hidden = true;
    for (const mode of panel.querySelectorAll('.size-field .mode[aria-expanded="true"]')) mode.setAttribute("aria-expanded", "false");
  }
  function openSizeMenu(axis, from) {
    sizeMenu ??= make("div", "size-menu");
    sizeMenu.setAttribute("role", "menu");
    if (!sizeMenu.isConnected) document.body.append(sizeMenu);
    const word = WORDS[axis];
    const now = sizeModeNow(axis);
    const item = (role, icon, label, run, checked = false) => {
      const made = button("", "", make("span", "tick", svg("check")), svg(icon), make("span", "label", label));
      made.setAttribute("role", role);
      made.removeAttribute("title");
      made.removeAttribute("aria-label");
      made.firstChild.firstChild.setAttribute("class", "tick-mark");
      made.children[1].setAttribute("class", "icon");
      if (role === "menuitemradio") made.setAttribute("aria-checked", String(checked));
      made.addEventListener("click", () => {
        closeSizeMenu();
        run();
      });
      return made;
    };
    const ways = !sizedByMode(data) ? [] : [
      item("menuitemradio", "sizeFixed", `Fixed ${word} (${round(data.size?.[axis] ?? 0)})`, () => send(sizeModeChanges(axis, "fixed")), now === "fixed"),
      item("menuitemradio", "sizeHug", "Hug contents", () => send(sizeModeChanges(axis, "hug")), now === "hug"),
      ...(flexParent(data) ? [item("menuitemradio", "sizeFill", "Fill container", () => send(sizeModeChanges(axis, "fill")), now === "fill")] : []),
    ];
    const limit = (which) =>
      item("menuitem", which === "min" ? "sizeMin" : "sizeMax", `Add ${which} ${word}…`, () => {
        limitsAsked.add(`${data.id} ${which}-${axis}`);
        for (const each of [...controls]) each.update();
        panel.querySelector(`input[aria-label="${which === "min" ? "Min" : "Max"} ${word}"]`)?.focus();
      });
    sizeMenu.replaceChildren(...ways, ...(ways.length ? [make("hr")] : []), limit("min"), limit("max"));
    // The icons are drawn across, for width: height's are the same turned upright.
    sizeMenu.classList.toggle("upright", axis === "height");
    sizeMenu.hidden = false;
    from.querySelector(".mode")?.setAttribute("aria-expanded", "true");
    const at = from.getBoundingClientRect();
    sizeMenu.style.left = `${Math.max(8, Math.min(at.left, innerWidth - (sizeMenu.offsetWidth || 220) - 8))}px`;
    sizeMenu.style.top = `${Math.min(at.bottom + 4, innerHeight - (sizeMenu.offsetHeight || 180) - 8)}px`;
    sizeMenu.querySelector('[aria-checked="true"]')?.focus();
  }
  addEventListener(
    "pointerdown",
    ({ target }) => {
      if (sizeMenu && !sizeMenu.hidden && !sizeMenu.contains(target) && !target.closest?.(".size-field .mode")) closeSizeMenu();
    },
    true,
  );
  addEventListener("keydown", (event) => {
    if (event.key === "Escape" && sizeMenu && !sizeMenu.hidden) {
      event.stopPropagation();
      closeSizeMenu();
    }
  }, true);
  /** W or H: the pixels, typed Fixed, and the way it's sized as the word at the end. */
  function sizeField(axis) {
    const made = typed([axis], {
      pre: axis === "width" ? "W" : "H", title: axis === "width" ? "Width" : "Height", step: 1, low: 0, clears: false,
      read: () => round(data.size?.[axis] ?? 0),
      write: (text) => {
        const value = Number.parseFloat(text);
        if (!Number.isFinite(value) || value < 0) return null;
        const size = { ...data.size, [axis]: value };
        const changes = sizeModeChanges(axis, "fixed", size);
        const other = axis === "width" ? "height" : "width";
        if (ratioLocked.get(data.id) && data.size?.[axis]) Object.assign(changes, sizeModeChanges(other, "fixed", { ...size, [other]: (value * data.size[other]) / data.size[axis] }));
        return changes;
      },
    });
    // What the way it's sized is read from, so the helper reads it too.
    collecting?.push("flex-grow", "align-self");
    const field = made.querySelector(".field");
    field.classList.add("size-field");
    field.dataset.axis = axis;
    const mode = button("mode", `How the ${WORDS[axis]} is set`);
    mode.setAttribute("aria-haspopup", "menu");
    mode.addEventListener("click", () => (sizeMenu && !sizeMenu.hidden ? closeSizeMenu() : openSizeMenu(axis, field)));
    field.querySelector("input").after(mode);
    controls.push({
      props: [], element: null,
      update: () => {
        // The way it's sized as a word, or only … (min and max) where there's no such thing.
        const modal = sizedByMode(data);
        mode.replaceChildren(modal ? MODES[sizeModeNow(axis)] ?? "" : svg("more"));
        mode.classList.toggle("more", !modal);
        const label = modal ? `How the ${WORDS[axis]} is set` : `More ${WORDS[axis]} options`;
        mode.title = label;
        mode.setAttribute("aria-label", label);
      },
    });
    return made;
  }
  /** W and H with the lock beside them, then any min and max rows. */
  function sizeLine() {
    const lock = button("lock", "Lock aspect ratio", svg("lock"));
    lock.addEventListener("click", () => {
      ratioLocked.set(data.id, !ratioLocked.get(data.id));
      lock.setAttribute("aria-pressed", String(Boolean(ratioLocked.get(data.id))));
    });
    const limitRow = (prop, pre, title) => only((each) => shownLimit(each, prop), num(prop, { pre, title, low: 0 }));
    const locking = control([], lock, () => lock.setAttribute("aria-pressed", String(Boolean(ratioLocked.get(data.id)))));
    locking.classList.add("trail-3");
    return make("div", "fields flat",
      make("div", "trail-row", line(sizeField("width"), sizeField("height")), locking),
      limitRow("min-width", "Min W", "Min width"),
      limitRow("max-width", "Max W", "Max width"),
      limitRow("min-height", "Min H", "Min height"),
      limitRow("max-height", "Max H", "Max height"),
    );
  }

  /* Sections */
  function section(title, when, build, open = true, key = title) {
    const props = [];
    collecting = props;
    const summary = make("summary", "", make("span", "", title.trim()), make("em"), svg("right"));
    const details = make("details", "", summary, make("div", "fields", ...build()));
    collecting = null;
    details.open = open;
    sections.push({ element: details, when, props, title: key, name: summary.firstChild });
    return details;
  }
  const always = () => true;
  const wordsOnly = ({ words }) => words;
  // A sketch's layer (the helper says what was drawn) gets what a design tool
  // shows; the CSS-only rest is for elements on a page.
  const onPage = ({ drawn }) => drawn === undefined;
  const pageOnly = (element) => only(onPage, element);
  const isFlex = ({ css }) => /flex$/.test(css.display);
  const isGrid = ({ css }) => /grid$/.test(css.display);
  const arranges = (each) => isFlex(each) || isGrid(each);
  const inFlex = ({ parent }) => /flex$/.test(parent);
  const inGrid = ({ parent }) => /grid$/.test(parent);
  const sides = ["top", "right", "bottom", "left"];
  const toSides = (pattern) => sides.map((side) => pattern.replaceAll("*", side));
  const LINES = ["none", "solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset"];
  const SPREAD = [
    ["normal", "Normal"], ["flex-start", "Start"], ["center", "Center"], ["flex-end", "End"], ["stretch", "Stretch"],
    ["space-between", "Space between"], ["space-around", "Space around"], ["space-evenly", "Space evenly"],
  ];
  const PLACES = [
    ["normal", "Normal"], ["stretch", "Stretch"], ["flex-start", "Start"], ["center", "Center"], ["flex-end", "End"], ["baseline", "Baseline"],
  ];
  const BLENDS = [
    "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light",
    "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity", "plus-lighter",
  ];
  /** One of the numbers in a property that holds two, such as `translate`. */
  function half(prop, at, usual, options) {
    const both = (css) => {
      const parts = css[prop] === "none" ? [usual, usual] : split(css[prop], " ");
      return [parts[0], parts[1] ?? (prop === "scale" ? parts[0] : usual)];
    };
    return typed([prop], {
      step: 1,
      read: (css) => tidy(both(css)[at]),
      write: (value) => {
        const parts = both(data.css);
        parts[at] = number(value) && !number(value)[2] && prop !== "scale" ? `${Number(value)}px` : value;
        return { [prop]: parts.join(" ") };
      },
      ...options,
    });
  }
  const flip = (at, icon, title) => {
    const made = button("", title, svg(icon));
    made.addEventListener("click", () => {
      const parts = data.css.scale === "none" ? ["1", "1"] : split(data.css.scale, " ");
      parts[1] ??= parts[0];
      parts[at] = String(-Number(parts[at]));
      send({ scale: parts.join(" ") });
    });
    return made;
  };

  /* The element itself: its words and attributes. */
  const named = make("div", "fields");
  named.style.padding = "0";
  let namedFor = "";
  section("Element", onPage, () => [
    line(
      typed(["@id"], { name: "ID", hint: "None", read: () => data.attributes.id ?? "", write: (value) => ({ "@id": value }) }),
    ),
    typed(["@class"], {
      name: "Class", hint: "None", tall: true,
      read: () => data.attributes.class ?? "",
      write: (value) => ({ "@class": value.replace(/\s+/g, " ") }),
    }),
    only(
      (each) => each.text !== null && !each.words,
      typed(["#text"], { name: "Text", tall: true, read: () => data.text ?? "", write: (value) => ({ "#text": value }) }),
    ),
    named,
  ]);
  section("Content", (each) => each.words && each.text !== null, () => [
    typed(["#text"], { title: "The words", tall: true, read: () => data.text ?? "", write: (value) => ({ "#text": value }) }),
  ]);
  function updateNamed() {
    const names = Object.keys(data.attributes).filter((name) => !["id", "class", "style"].includes(name));
    const now = `${data.id} ${names.join(" ")}`;
    if (now === namedFor) return;
    namedFor = now;
    const gone = new Set(named.children);
    for (let at = controls.length - 1; at >= 0; at--) if (gone.has(controls[at].element)) controls.splice(at, 1);
    named.replaceChildren(
      ...names.map((name) =>
        typed([`@${name}`], {
          name, read: () => data.attributes[name] ?? "", write: (value) => ({ [`@${name}`]: value }),
        }),
      ),
    );
  }

  section("Position", always, () => [
    pageOnly(pick("position", [["static", "Static"], ["relative", "Relative"], ["absolute", "Absolute"], ["fixed", "Fixed"], ["sticky", "Sticky"]], { name: "Type" })),
    only((each) => onPage(each) && each.css.position !== "static", fourWay(["top", "right", "bottom", "left"], { name: "Inset", icon: "inset" })),
    pageOnly(line(
      half("translate", 0, "0px", { pre: "X", name: "Move", title: "Move across" }),
      half("translate", 1, "0px", { pre: "Y", title: "Move down" }),
    )),
    line(
      typed(["rotate"], {
        name: "Rotation", pre: "turn", title: "Rotation", step: 1,
        read: (css) => (css.rotate === "none" ? "0°" : css.rotate.replace(/^(-?[\d.]+)deg$/, (_, turn) => `${round(Number(turn))}°`)),
        write: (value) => ({ rotate: number(value.replace("°", "")) && !number(value.replace("°", ""))[2] ? `${Number.parseFloat(value)}deg` : value }),
      }),
      control([], make("div", "choice", flip(0, "flipX", "Flip across"), flip(1, "flipY", "Flip up and down")), () => {}),
    ),
    pageOnly(line(
      half("scale", 0, "1", { pre: "X", name: "Scale", title: "Scale across", step: 0.05 }),
      half("scale", 1, "1", { pre: "Y", title: "Scale down", step: 0.05 }),
    )),
    pageOnly(line(num("z-index", { name: "Z-index", unit: "" }), pick("float", ["none", "left", "right"], { name: "Float" }))),
    pageOnly(text("transform", { name: "Transform" })),
    pageOnly(text("transform-origin", { name: "Transform origin" })),
  ]);

  section("In its parent", (each) => inFlex(each) || inGrid(each), () => [
    // In an auto layout frame: Fixed, Hug or Fill on each axis, whichever way the frame runs.
    // Fill means another property in a row than in a column: several layers in both kinds can't share one.
    // On a page and for a sketch's texts; its frames and shapes have them in their W and H fields (sizeLine).
    only((each) => !sizedLayer(each) && inFlex(each) && !(each.count && !each.parentDirection), line(sizeMode("width", "W"), sizeMode("height", "H"))),
    choose("align-self", [
      ["auto", "Auto"], ["flex-start", "top", "Start"], ["center", "middle", "Center"], ["flex-end", "bottom", "End"], ["stretch", "stretch", "Stretch"],
    ], { name: "Align self" }),
    only(inGrid, choose("justify-self", [
      ["auto", "Auto"], ["start", "start", "Start"], ["center", "center", "Center"], ["end", "end", "End"], ["stretch", "stretch", "Stretch"],
    ], { name: "Justify self" })),
    only((each) => onPage(each) && inFlex(each), line(
      num("flex-grow", { name: "Grow", unit: "", low: 0 }), num("flex-shrink", { name: "Shrink", unit: "", low: 0 }), num("flex-basis", { name: "Basis", low: 0 }),
    )),
    only(inGrid, line(text("grid-column-start", { name: "Column" }), text("grid-column-end", { name: "to" }), text("grid-row-start", { name: "Row" }), text("grid-row-end", { name: "to" }))),
    pageOnly(num("order", { name: "Order", unit: "" })),
  ]);

  /** Fixed, Hug or Fill for one axis of a layer in an auto layout frame. */
  function sizeMode(axis, name) {
    const facts = () => ({
      axis,
      sized: data.sized,
      grow: data.css["flex-grow"],
      alignSelf: data.css["align-self"],
      parentDirection: data.parentDirection,
      parentAlign: data.parentAlign,
    });
    const made = choose(axis, [["fixed", "Fixed", "Fixed: a set size"], ["hug", "Hug", "Hug: as big as its contents"], ["fill", "Fill", "Fill: the room in its frame"]], {
      name,
      read: () => window.sizeModeOf(facts()),
      write: (mode) => window.sizeModeCss({ axis, mode, parentDirection: data.parentDirection, size: data.size, page: !data.drawn && !data.count }),
    });
    // What the mode is read from, so the helper reads it too.
    collecting?.push("flex-grow", "align-self");
    return made;
  }
  /* Where children sit. Which property is across depends on the direction. */
  const spots = ["flex-start", "center", "flex-end"];
  const plain = (value) => ({ start: "flex-start", end: "flex-end", normal: "flex-start", stretch: "flex-start", left: "flex-start", right: "flex-end" })[value] ?? value;
  const upright = (each) => isFlex(each) && each.css["flex-direction"].startsWith("column");
  function pad() {
    const grid = make("div", "pad");
    for (const down of [0, 1, 2])
      for (const across of [0, 1, 2]) {
        const made = button("", `${["Top", "Middle", "Bottom"][down]} ${["left", "center", "right"][across]}`);
        made.addEventListener("click", () => {
          const [main, cross] = upright(data) ? [down, across] : [across, down];
          send(isGrid(data)
            ? { "justify-items": spots[across], "align-items": spots[down] }
            : { "justify-content": spots[main], "align-items": spots[cross] });
        });
        grid.append(made);
      }
    return control(["justify-content", "align-items"], grid, () => {
      const { css } = data;
      // Spread out, children take the whole line; anything else has no one place.
      const places = (value) => (value.startsWith("space-") ? [0, 1, 2] : [spots.indexOf(plain(value))]);
      const main = places(css[isGrid(data) ? "justify-items" : "justify-content"]);
      const cross = places(css["align-items"]);
      const [across, down] = upright(data) ? [cross, main] : [main, cross];
      [...grid.children].forEach((each, at) =>
        each.setAttribute("aria-pressed", String(across.includes(at % 3) && down.includes(Math.floor(at / 3)))),
      );
    }, "Alignment");
  }
  /** Lights up the margin or padding on the page while it's pointed at, and while it's being edited. */
  let unlight = () => {};
  function lights(outer) {
    const lit = { over: null, editing: null, left: null };
    // A spacing field says which it is, and which side (none for every side).
    const find = (target) => {
      const field = target?.closest?.("[data-spacing]");
      if (!field) return null;
      return { kind: field.dataset.spacing, side: field.dataset.side === undefined ? null : Number(field.dataset.side) };
    };
    const tellLit = () => light(Object.values(lit).filter(Boolean));
    const set = (how, target) => {
      lit[how] = find(target);
      tellLit();
    };
    // What's typed is only put on the page on the way out of the field. Stay
    // lit for a moment, so the new size is seen.
    let typedAt = -Infinity;
    let leaving = 0;
    unlight = () => {
      clearTimeout(leaving);
      lit.left = null;
      tellLit();
    };
    outer.addEventListener("change", () => (typedAt = performance.now()));
    outer.addEventListener("pointerover", (event) => set("over", event.target));
    outer.addEventListener("pointerleave", () => set("over", null));
    outer.addEventListener("focusin", (event) => {
      unlight();
      set("editing", event.target);
    });
    outer.addEventListener("focusout", (event) => {
      if (!outer.contains(event.relatedTarget) && performance.now() - typedAt < 100) {
        lit.left = find(event.target);
        clearTimeout(leaving);
        leaving = setTimeout(unlight, 1500);
      }
      set("editing", null);
    });
    return outer;
  }
  /** Says when the contents are bigger than the box, with a way to make them fit. */
  const spilling = (prop, how, fits, amount) => {
    const much = (each) => (each.spill ? Math.round(amount(each.spill)) : 0);
    const words = make("span");
    const fit = button("text-button", "", `Fit ${prop}`);
    fit.addEventListener("click", () => send({ [prop]: fits }));
    controls.push({ props: [], element: null, update: () => (words.textContent = `Contents are ${much(data)}px ${how}`) });
    return only((each) => much(each) > 0, make("div", "spilling", words, fit));
  };
  const beside = (first, ...rest) => make("div", "beside", first, make("div", "fields", ...rest));
  /** How words take up room: as wide as they are, or wrapped to a width. */
  const resizing = () => {
    const { width, height } = data.sized;
    if (width === "max-content") return "hug";
    if (width === "auto") return data.css.display === "inline" ? "hug" : "fill";
    return height === "auto" ? "wrapped" : "fixed";
  };
  const resize = (how) => {
    const { width, height } = data.size;
    // Width and height do nothing to words inside a line.
    const box = data.css.display === "inline" ? { display: "inline-block" } : {};
    if (how === "hug") return { width: "max-content", height: "auto", ...box };
    if (how === "fill") return { width: "auto", height: "auto", ...(box.display ? { display: "block" } : {}) };
    return { width: `${round(width)}px`, height: how === "fixed" ? `${round(height)}px` : "auto", ...box };
  };
  section("Layout", always, () => [
    only(wordsOnly, choose("width", [
      ["hug", "hug", "Hug: as wide as the words"], ["fill", "fill", "Fill: as wide as there's room"],
      ["wrapped", "wrapped", "Fixed width, as tall as it needs"], ["fixed", "fixed", "Fixed width and height"],
    ], { name: "Resizing", read: resizing, write: resize })),
    // Size, as design tools show it: the letter says which, so there's no label.
    only((each) => !sizedLayer(each), line(
      num("width", { pre: "W", title: "Width", low: 0, presets: [["fit-content", "Hug contents"], ["100%", "Fill"], ["auto", "Auto"]] }),
      num("height", { pre: "H", title: "Height", low: 0, presets: [["auto", "Hug contents"], ["100%", "Fill"]] }),
    )),
    only(sizedLayer, sizeLine()),
    spilling("height", "taller", "auto", ({ top, bottom }) => top + bottom),
    spilling("width", "wider", "fit-content", ({ left, right }) => left + right),
    pageOnly(line(num("min-width", { pre: "Min W", title: "Min width", low: 0 }), num("max-width", { pre: "Max W", title: "Max width", low: 0 }))),
    pageOnly(line(num("min-height", { pre: "Min H", title: "Min height", low: 0 }), num("max-height", { pre: "Max H", title: "Max height", low: 0 }))),
    pageOnly(choose("display", [["block", "Block"], ["flex", "Flex"], ["grid", "Grid"], ["inline", "Inline"], ["none", "None"]], { name: "Display" })),
    only((each) => onPage(each) && !["block", "flex", "grid", "inline", "none"].includes(each.css.display),
      pick("display", ["inline-block", "inline-flex", "inline-grid", "list-item", "table", "contents", "flow-root"], { title: "Display" })),
    // A sketch's frame: its layers placed freely, or in auto layout.
    only(({ drawn }) => drawn === "frame", choose("display", [["block", "Free"], ["flex", "Flex"]], {
      name: "Display", read: (css) => (/flex$/.test(css.display) ? "flex" : "block"),
    })),
    only(isFlex, line(
      choose("flex-direction", [
        ["row", "row", "Across"], ["column", "column", "Down"], ["row-reverse", "rowBack", "Across, reversed"], ["column-reverse", "columnBack", "Down, reversed"],
      ], { name: "Direction" }),
      choose("flex-wrap", [["nowrap", "No"], ["wrap", "Yes"], ["wrap-reverse", "Up"]], { name: "Wrap" }),
    )),
    only(isGrid, text("grid-template-columns", { name: "Columns" })),
    only(isGrid, text("grid-template-rows", { name: "Rows" })),
    only(isGrid, pick("grid-auto-flow", ["row", "column", "dense", "row dense", "column dense"], { name: "Flow" })),
    only(arranges, beside(
      pad(),
      only(isFlex, pick("justify-content", SPREAD, { name: "Justify" })),
      only(isGrid, pick("justify-items", PLACES, { name: "Justify" })),
      pick("align-items", PLACES, { name: "Align" }),
    )),
    only(arranges, line(
      num("column-gap", { name: "Gap", pre: "columns", low: 0, title: "Space between columns" }),
      num("row-gap", { pre: "rows", low: 0, title: "Space between rows" }),
    )),
    only((each) => isGrid(each) || (isFlex(each) && each.css["flex-wrap"] !== "nowrap"), pick("align-content", SPREAD, { name: "Align lines" })),
    lights(make("div", "fields flat",
      only((each) => onPage(each) || each.drawn === "frame", fourWay(toSides("padding-*"), { name: "Padding", icon: "padding", low: 0, spacing: "padding" })),
      pageOnly(fourWay(toSides("margin-*"), { name: "Margin", icon: "margin", spacing: "margin" })),
    )),
    pageOnly(line(
      pick("overflow-x", ["visible", "hidden", "clip", "auto", "scroll"], { name: "Overflow across" }),
      pick("overflow-y", ["visible", "hidden", "clip", "auto", "scroll"], { name: "Overflow down" }),
    )),
    pageOnly(line(pick("box-sizing", [["border-box", "Border box"], ["content-box", "Content box"]], { name: "Sizing" }), text("aspect-ratio", { name: "Aspect ratio" }))),
  ]);

  /* Text. Selecting words puts these first; see ORDERS. */
  const percent = (value, css) => `${round((Number.parseFloat(value) / Number.parseFloat(css["font-size"])) * 100)}%`;
  section("Typography", (each) => onPage(each) || each.words, () => [
    typed(["font-family"], {
      title: "Font", read: (css) => css["font-family"], write: (value) => ({ "font-family": value }),
      presets: () => data.fonts, listed: true, preview: (font) => ({ fontFamily: font }),
    }),
    line(
      menuPick("font-weight", [
        ["100", "Thin"], ["200", "Extra light"], ["300", "Light"], ["400", "Regular"], ["500", "Medium"],
        ["600", "Semibold"], ["700", "Bold"], ["800", "Extra bold"], ["900", "Black"],
      ], {
        title: "Weight",
        // Each weight in itself, in the element's own font.
        preview: (weight) => ({ fontWeight: weight, fontFamily: data.css["font-family"] }),
      }),
      num("font-size", { title: "Size", low: 0, listed: true, presets: ["10", "11", "12", "13", "14", "16", "20", "24", "32", "40", "48", "64", "96", "128"] }),
    ),
    line(
      typed(["line-height"], {
        name: "Line height", pre: "lineHeight", title: "Line height", step: 1, low: 0, listed: true, presets: ["Auto", "100%", "120%", "140%", "150%", "175%", "200%"],
        read: (css) => (css["line-height"] === "normal" ? "Auto" : tidy(css["line-height"])),
        write: (value) => ({ "line-height": /^auto$/i.test(value) ? "normal" : number(value) && !number(value)[2] ? `${Number(value)}px` : value }),
      }),
      typed(["letter-spacing"], {
        name: "Letter spacing", pre: "letterSpacing", title: "Letter spacing, as a share of the size", step: 1,
        read: (css) => (css["letter-spacing"] === "normal" ? "0%" : percent(css["letter-spacing"], css)),
        write: (value) => {
          const parts = number(value);
          if (!parts || !["", "%"].includes(parts[2])) return { "letter-spacing": value };
          return { "letter-spacing": `${round(Number(parts[1])) / 100}em` };
        },
      }),
    ),
    line(
      choose("text-align", [
        ["left", "textLeft", "Align left"], ["center", "textCenter", "Align center"], ["right", "textRight", "Align right"], ["justify", "textJustify", "Justify"],
      ], { name: "Alignment", read: (css) => ({ start: css.direction === "rtl" ? "right" : "left", end: css.direction === "rtl" ? "left" : "right" })[css["text-align"]] ?? css["text-align"] }),
      choose("align-content", [["start", "up", "Align top"], ["center", "between", "Align middle"], ["end", "toDown", "Align bottom"]], {
        read: (css) => ({ normal: "start", "flex-start": "start", "flex-end": "end" })[css["align-content"]] ?? css["align-content"],
      }),
    ),
    line(
      choose("font-style", [["normal", "Aa", "Upright"], ["italic", "italic", "Italic"]], { name: "Style" }),
      choose("text-transform", [["none", "–", "As typed"], ["uppercase", "AG", "Uppercase"], ["lowercase", "ag", "Lowercase"], ["capitalize", "Ag", "Title case"]], { name: "Case" }),
    ),
    pageOnly(choose("text-decoration-line", [
      ["none", "–", "No line"],
      ["underline", make("span", "deco underline", "U"), "Underline"],
      ["line-through", make("span", "deco strike", "S"), "Strikethrough"],
      ["overline", make("span", "deco over", "O"), "Overline"],
    ], { name: "Decoration" })),
    only((each) => onPage(each) && each.css["text-decoration-line"] !== "none", make("div", "fields flat",
      line(
        pick("text-decoration-style", [["solid", "Solid"], ["dashed", "Dashed"], ["dotted", "Dotted"], ["wavy", "Wavy"], ["double", "Double"]], { name: "Line style" }),
        num("text-decoration-thickness", { name: "Thickness" }), num("text-underline-offset", { name: "Offset" }),
      ),
      tint("text-decoration-color", "Line color"),
    )),
    pageOnly(line(num("margin-bottom", { name: "Paragraph spacing" }), num("text-indent", { name: "Indent" }))),
    pageOnly(typed(["-webkit-line-clamp"], {
      clears: false, name: "Truncate after", title: "Lines to show before it's cut off", step: 1, low: 0, hint: "Never",
      read: (css) => (/^\d+$/.test(css["-webkit-line-clamp"]) ? `${css["-webkit-line-clamp"]} line${css["-webkit-line-clamp"] === "1" ? "" : "s"}` : "Never"),
      write: (value) => {
        const lines = Number.parseInt(value, 10) || 0;
        const also = ["display", "-webkit-box-orient", "overflow-x", "overflow-y"];
        if (lines < 1) return { "-webkit-line-clamp": "none", ...Object.fromEntries(also.map((prop) => [prop, null])) };
        return { "-webkit-line-clamp": String(lines), display: "-webkit-box", "-webkit-box-orient": "vertical", "overflow-x": "hidden", "overflow-y": "hidden" };
      },
    })),
  ]);
  section("Type details", onPage, () => [
    line(
      pick("font-variant-numeric", [
        ["normal", "Normal"], ["tabular-nums", "Same width"], ["oldstyle-nums", "Old style"], ["lining-nums", "Lining"],
        ["slashed-zero", "Slashed zero"], ["diagonal-fractions", "Fractions"],
      ], { name: "Numbers" }),
      pick("font-variant-caps", [["normal", "Normal"], ["small-caps", "Small caps"], ["all-small-caps", "All small caps"]], { name: "Capitals" }),
    ),
    line(
      choose("font-variant-ligatures", [["normal", "On"], ["none", "Off"]], { name: "Ligatures" }),
      choose("font-kerning", [["auto", "Auto"], ["normal", "On"], ["none", "Off"]], { name: "Kerning" }),
    ),
    text("font-feature-settings", { name: "Features", hint: '"ss01", "cv11"' }),
    text("font-variation-settings", { name: "Variable axes", hint: '"wght" 520' }),
    line(
      pick("white-space", ["normal", "nowrap", "pre", "pre-wrap", "pre-line", "break-spaces"], { name: "White space" }),
      pick("text-wrap-style", [["auto", "Auto"], ["balance", "Balance"], ["pretty", "Pretty"]], { name: "Line breaks" }),
    ),
    line(
      pick("overflow-wrap", [["normal", "Normal"], ["break-word", "Break word"], ["anywhere", "Anywhere"]], { name: "Long words" }),
      choose("hyphens", [["manual", "Off"], ["auto", "On"]], { name: "Hyphens" }),
    ),
    line(num("word-spacing", { name: "Word spacing" }), pick("vertical-align", ["baseline", "top", "middle", "bottom", "text-top", "text-bottom", "sub", "super"], { name: "Baseline" })),
  ], false);

  /* What words are painted with: a color, or a gradient that shows through them. */
  const gradient = () => {
    const [, inside] = /^linear-gradient\((.*)\)$/.exec(data.css["background-image"]) ?? [];
    const parts = inside ? split(inside, ",") : [];
    const turned = /deg$/.test(parts[0] ?? "");
    return {
      angle: turned ? Number.parseFloat(parts[0]) : 180,
      stops: (turned ? parts.slice(1) : parts).map((each) => split(each, " ")[0]),
    };
  };
  const isGradient = ({ css }) =>
    css["background-clip"] === "text" && rgba(css["-webkit-text-fill-color"])[3] === 0 && css["background-image"].startsWith("linear-gradient");
  const paint = (angle, stops) => send({ "background-image": `linear-gradient(${angle}deg, ${stops.join(", ")})` });
  const stopField = (last) => {
    const at = () => (last ? gradient().stops.length - 1 : 0);
    const field = colorField(
      () => gradient().stops[at()] ?? "transparent",
      (color) => {
        const { angle, stops } = gradient();
        stops[at()] = color;
        paint(angle, stops);
      },
    );
    return control(["background-image"], field, () => field.show(), last ? "To" : "From");
  };
  section("Fill ", wordsOnly, () => [
    control(["-webkit-text-fill-color", "background-clip", "background-image"], (() => {
      const group = make("div", "choice");
      for (const [face, go] of [
        ["Solid", () => isGradient(data) && send({ "-webkit-text-fill-color": "currentcolor", "background-clip": "border-box", "background-image": "none" })],
        ["Gradient", () => isGradient(data) || send({
          "-webkit-text-fill-color": "transparent", "background-clip": "text",
          "background-image": `linear-gradient(90deg, ${data.css.color}, #8A4BDB)`,
        })],
      ]) {
        const made = button("", face, face);
        made.addEventListener("click", go);
        group.append(made);
      }
      controls.push({ props: [], element: null, update: () => {
        group.firstChild.setAttribute("aria-pressed", String(!isGradient(data)));
        group.lastChild.setAttribute("aria-pressed", String(isGradient(data)));
      } });
      return group;
    })(), () => {}),
    only((each) => !isGradient(each), tint("color")),
    only(isGradient, make("div", "fields flat",
      stopField(false), stopField(true),
      typed(["background-image"], {
        clears: false, name: "Angle", pre: "turn", title: "Angle", step: 1,
        read: () => `${round(gradient().angle)}°`,
        write: (value) => {
          const turn = Number.parseFloat(value);
          if (!Number.isFinite(turn)) return null;
          const { stops } = gradient();
          return { "background-image": `linear-gradient(${turn}deg, ${stops.join(", ")})` };
        },
      }),
    )),
    pageOnly(line(num("-webkit-text-stroke-width", { name: "Outline", low: 0 }), tint("-webkit-text-stroke-color", "Outline color"))),
  ]);
  section("Text color", (each) => !each.words && onPage(each), () => [tint("color")]);

  const corners = ["top-left", "top-right", "bottom-right", "bottom-left"].map((each) => `border-${each}-radius`);
  section("Appearance", always, () => [
    line(
      typed(["opacity"], {
        name: "Opacity", step: 1, low: 0, high: 100,
        read: (css) => `${round(Number(css.opacity) * 100)}%`,
        write: (value) => (number(value) ? { opacity: String(within(Number.parseFloat(value) / 100)) } : null),
      }),
      pageOnly(pick("mix-blend-mode", BLENDS, { name: "Blend" })),
    ),
    fourWay(corners, { name: "Corner radius", icon: "corner", corners: true, low: 0 }),
    // Layers hides a sketch's layer.
    pageOnly(choose("visibility", [["visible", "Shown"], ["hidden", "Hidden"]], { name: "Visibility" })),
    only(({ tag }) => ["img", "video", "canvas"].includes(tag), line(
      pick("object-fit", ["fill", "contain", "cover", "none", "scale-down"], { name: "Fit" }), text("object-position", { name: "Fit position" }),
    )),
  ]);

  // A sketch's text is filled with its color (the "Fill " section): no background or border.
  const notSketchText = (each) => onPage(each) || !each.words;
  section("Fill", notSketchText, () => [
    tint("background-color"),
    only(({ svg: drawing }) => drawing, text("fill", { name: "SVG fill" })),
    only((each) => onPage(each) || each.css["background-image"] !== "none", text("background-image", { name: "Image or gradient", hint: "linear-gradient(…)" })),
    only(({ css }) => css["background-image"] !== "none", make("div", "fields",
      line(text("background-size", { name: "Size" }), text("background-position", { name: "Position" })),
      line(
        pick("background-repeat", ["repeat", "no-repeat", "repeat-x", "repeat-y", "space", "round"], { name: "Repeat" }),
        pick("background-clip", ["border-box", "padding-box", "content-box", "text"], { name: "Clip" }),
      ),
    )),
  ]);

  const widths = toSides("border-*-width");
  const styles = toSides("border-*-style");
  const shades = toSides("border-*-color");
  const stroke = colorField(
    () => data.css[shades[0]],
    (color) => send(Object.fromEntries(shades.map((prop) => [prop, color]))),
  );
  section("Stroke", notSketchText, () => [
    control(shades, stroke, () => stroke.show(), "Color"),
    choose(styles[0], [["none", "–", "No line"], ["solid", "lineSolid", "Solid"], ["dashed", "lineDashed", "Dashed"], ["dotted", "lineDotted", "Dotted"]], {
      name: "Style", write: (value) => Object.fromEntries(styles.map((prop) => [prop, value])),
    }),
    fourWay(widths, {
      name: "Width", icon: "strokeWidth", low: 0,
      // A width needs a style to show, so give it one; a new stroke starts black and opaque,
      // not in whatever color the text is.
      write: (value, which) => {
        const width = number(value) && !number(value)[2] ? `${Number(value)}px` : value;
        const changes = Object.fromEntries(which.map((prop) => [prop, width]));
        if (Number.parseFloat(width) > 0)
          for (const prop of which.map((each) => each.replace("-width", "-style")))
            if (data.css[prop] === "none") {
              changes[prop] = "solid";
              changes[prop.replace("-style", "-color")] = "#000000";
            }
        return changes;
      },
    }),
    pageOnly(tint("outline-color", "Outline")),
    pageOnly(line(num("outline-width", { name: "Width", low: 0 }), pick("outline-style", LINES, { name: "Style" }), num("outline-offset", { name: "Offset" }))),
    only(({ svg: drawing }) => drawing, line(text("stroke", { name: "SVG stroke" }), num("stroke-width", { name: "Width", low: 0 }))),
  ]);

  /* Shadows, one at a time rather than as one long value. */
  const shadows = make("div", "fields");
  shadows.style.padding = "0";
  const readShadows = () =>
    data.css["box-shadow"] === "none"
      ? []
      : split(data.css["box-shadow"], ",").map((each) => {
          const parts = split(each, " ");
          const lengths = parts.filter((part) => number(part)).map((part) => Number.parseFloat(part));
          return {
            inset: parts.includes("inset"),
            color: parts.find((part) => part !== "inset" && !number(part)) ?? "rgba(0, 0, 0, 1)",
            lengths: [0, 1, 2, 3].map((at) => lengths[at] ?? 0),
          };
        });
  const writeShadows = (list) =>
    send({
      "box-shadow": list.map(({ inset, color, lengths }) => `${inset ? "inset " : ""}${lengths.map((each) => `${each}px`).join(" ")} ${color}`).join(", ") || "none",
    });
  let shadowControls = [];
  let shadowCount = -1;
  function drawShadows() {
    const count = readShadows().length;
    if (count !== shadowCount) {
      shadowCount = count;
      for (const each of shadowControls) controls.splice(controls.indexOf(each), 1);
      const before = controls.length;
      shadows.replaceChildren(
        ...Array.from({ length: count }, (_, at) => {
          const change = (edit) => {
            const list = readShadows();
            if (list[at]) edit(list[at]);
            return list;
          };
          const length = (part, pre, title, low) =>
            typed(["box-shadow"], {
              clears: false, pre, title, step: 1, low,
              read: () => round(readShadows()[at]?.lengths[part] ?? 0),
              write: (value) => {
                if (!number(value)) return null;
                writeShadows(change((each) => (each.lengths[part] = Number.parseFloat(value))));
                return {};
              },
            });
          const field = colorField(() => readShadows()[at]?.color ?? "transparent", (color) => writeShadows(change((each) => (each.color = color))));
          const remove = button("text-button", "", "Remove");
          remove.addEventListener("click", () => writeShadows(readShadows().filter((_each, other) => other !== at)));
          const where = choose("box-shadow", [["out", "Outside"], ["in", "Inside"]], {
            read: () => (readShadows()[at]?.inset ? "in" : "out"),
            write: (value) => {
              writeShadows(change((each) => (each.inset = value === "in")));
              return {};
            },
          });
          return make("div", "shadow",
            control(["box-shadow"], field, () => field.show()),
            line(length(0, "X", "Across"), length(1, "Y", "Down"), length(2, "B", "Blur", 0), length(3, "S", "Spread")),
            line(where, remove),
          );
        }),
      );
      shadowControls = controls.slice(before);
      for (const each of shadowControls) each.update();
    }
  }
  section("Effects", always, () => {
    const add = button("text-button", "", "Add shadow");
    add.addEventListener("click", () => writeShadows([...readShadows(), { inset: false, color: "rgba(0, 0, 0, 0.25)", lengths: [0, 4, 12, 0] }]));
    return [
      control(["box-shadow"], shadows, () => {}, "Shadows"),
      add,
      pageOnly(text("text-shadow", { name: "Text shadow", hint: "0 1px 2px black" })),
      pageOnly(text("filter", { name: "Filter", hint: "blur(4px)" })),
      pageOnly(text("backdrop-filter", { name: "Background filter", hint: "blur(8px)" })),
      pageOnly(text("clip-path", { name: "Clip path" })),
    ];
  });

  /*
   * A sketch's shape: Position, Layout, Appearance, Fill, Stroke, Effects and
   * Export, as a design tool has them. Each maps onto CSS the sketch writes as
   * classes (cssOps), except where it is: a layer's place on a sketch is the
   * sketch's to say (sketches.js, window.mergetraySketchShape).
   */
  const SHAPE_KINDS = new Set(["rect", "ellipse", "line", "polygon", "star"]);
  const isShape = ({ drawn }) => SHAPE_KINDS.has(drawn);
  const drawnInSvg = ({ drawn }) => drawn === "line" || drawn === "polygon" || drawn === "star";
  const sketchShape = () => window.mergetraySketchShape ?? null;
  /** A shape's section: its title, and a + in its header when it has one. */
  function shapeSection(title, build, { when = always, add = null, addTitle = "", open = true } = {}) {
    const details = section(title, (each) => isShape(each) && when(each), build, open, `Shape ${title.toLowerCase()}`);
    sections.at(-1).shape = true;
    if (add !== false) {
      const plus = button("add", addTitle || `Add ${title.toLowerCase()}`, svg("plus"));
      if (!add) plus.disabled = true;
      plus.addEventListener("click", (event) => {
        // The header's + adds; it doesn't fold the section.
        event.preventDefault();
        event.stopPropagation();
        add?.();
      });
      const summary = details.querySelector("summary");
      summary.insertBefore(plus, summary.lastChild);
    }
    return details;
  }

  shapeSection("Position", () => {
    const aligner = (side, icon, title) => {
      const made = button("", title, svg(icon));
      made.addEventListener("click", () => sketchShape()?.align(side));
      return made;
    };
    const across = make("div", "choice", aligner("left", "start", "Align left"), aligner("center", "center", "Align center"), aligner("right", "end", "Align right"));
    const down = make("div", "choice", aligner("top", "top", "Align top"), aligner("middle", "middle", "Align middle"), aligner("bottom", "bottom", "Align bottom"));
    const place = (axis) =>
      typed([], {
        pre: axis.toUpperCase(), title: axis.toUpperCase(), step: 1, clears: false,
        read: () => {
          const at = sketchShape()?.place();
          return at ? round(at[axis]) : "";
        },
        write: (text) => {
          const value = Number.parseFloat(text);
          if (!Number.isFinite(value)) return null;
          sketchShape()?.moveTo({ [axis]: value });
          return {};
        },
      });
    const quarter = button("", "Rotate 90°", svg("rotate90"));
    quarter.addEventListener("click", () => {
      const turn = data.css.rotate === "none" ? 0 : Number.parseFloat(data.css.rotate) || 0;
      send({ rotate: `${(((turn + 90) % 360) + 360) % 360}deg` });
    });
    return [
      control([], make("div", "line", across, down), () => {
        const can = sketchShape()?.canAlign?.() ?? false;
        for (const each of [...across.children, ...down.children]) each.disabled = !can;
      }, "Alignment"),
      line(place("x"), place("y")),
      line(
        typed(["rotate"], {
          name: "Rotation", pre: "turn", title: "Rotation", step: 1,
          read: (css) => (css.rotate === "none" ? "0°" : css.rotate.replace(/^(-?[\d.]+)deg$/, (_, turn) => `${round(Number(turn))}°`)),
          write: (value) => {
            const degrees = Number.parseFloat(value.replace("°", ""));
            return Number.isFinite(degrees) ? { rotate: `${degrees}deg` } : null;
          },
        }),
        control([], make("div", "choice", quarter, flip(0, "flipX", "Flip across"), flip(1, "flipY", "Flip up and down")), () => {}),
      ),
    ];
  });

  shapeSection("Layout", () => [sizeLine()], { add: false });

  shapeSection("Appearance", () => {
    const eye = button("eye", "Hide", svg("eye"));
    eye.addEventListener("click", () => send({ visibility: data.css.visibility === "hidden" ? null : "hidden" }));
    const hiding = control(["visibility"], eye, () => {
      const hidden = data.css.visibility === "hidden";
      eye.replaceChildren(svg(hidden ? "eyeOff" : "eye"));
      eye.title = hidden ? "Show" : "Hide";
      eye.setAttribute("aria-label", eye.title);
      eye.setAttribute("aria-pressed", String(hidden));
    });
    hiding.classList.add("trail-3");
    return [
      make("div", "trail-row",
        typed(["opacity"], {
          name: "Opacity", step: 1, low: 0, high: 100,
          read: (css) => `${round(Number(css.opacity) * 100)}%`,
          write: (value) => (number(value) ? { opacity: String(within(Number.parseFloat(value) / 100)) } : null),
        }),
        hiding,
      ),
      // SVG shapes have no corners to round.
      only((each) => !drawnInSvg(each), fourWay(corners, { name: "Corner radius", icon: "corner", corners: true, low: 0 })),
    ];
  }, { add: false });

  /*
   * Fills, the top one first. A rectangle's bottom fill is its background color and the
   * ones over it are background layers of one color each; a polygon's or star's is its
   * SVG fill. A hidden fill is its color at no opacity, and shows again as it was.
   */
  const fillList = make("div", "fields");
  fillList.style.padding = "0";
  const fillWas = new Map(); // `${layer} ${fill}`: its opacity before it was hidden
  const NO_COLOR = "rgba(0, 0, 0, 0)";
  function readFills() {
    if (drawnInSvg(data)) return data.css.fill && data.css.fill !== "none" ? [data.css.fill] : [];
    const base = data.css["background-color"];
    const image = data.css["background-image"];
    const layers = image && image !== "none" ? split(image, ",").map((layer) => {
      const inside = /^linear-gradient\((.*)\)$/.exec(layer)?.[1];
      const stops = inside ? split(inside, ",") : [];
      return stops.length === 2 && stops[0] === stops[1] ? stops[0] : null;
    }) : [];
    // A real image or gradient isn't a fill here: it's kept as it is, under one fill.
    if (layers.some((each) => each === null)) return base && base !== NO_COLOR ? [base] : [];
    return [...layers, ...(base && base !== NO_COLOR ? [base] : [])];
  }
  const keepsImage = () => !drawnInSvg(data) && data.css["background-image"] !== "none" && readFills().length <= 1 && split(data.css["background-image"], ",").some((layer) => !/^linear-gradient\(/.test(layer));
  function writeFills(list) {
    if (drawnInSvg(data)) return send({ fill: list[0] ?? null });
    const base = list.at(-1) ?? null;
    const layers = list.slice(0, -1);
    if (keepsImage()) return send({ "background-color": base });
    const image = layers.length ? layers.map((color) => `linear-gradient(${color}, ${color})`).join(", ") : null;
    // The layers over the bottom fill only when there are some, or were.
    send({ "background-color": base, ...(image || data.css["background-image"] !== "none" ? { "background-image": image } : {}) });
  }
  let fillControls = [];
  let fillCount = -1;
  function drawFills() {
    if (!isShape(data)) return;
    const count = readFills().length;
    if (count === fillCount) return;
    fillCount = count;
    for (const each of fillControls) controls.splice(controls.indexOf(each), 1);
    const before = controls.length;
    fillList.replaceChildren(
      ...Array.from({ length: count }, (_, at) => {
        const change = (color) => {
          const list = readFills();
          list[at] = color;
          writeFills(list);
        };
        const field = colorField(() => readFills()[at] ?? "transparent", (color) => change(color));
        const eye = button("eye", "Hide fill", svg("eye"));
        eye.addEventListener("click", () => {
          const parts = [...rgba(readFills()[at] ?? "transparent")];
          const key = `${data.id} ${at}`;
          if (parts[3] > 0) {
            fillWas.set(key, parts[3]);
            parts[3] = 0;
          } else parts[3] = fillWas.get(key) ?? 1;
          change(colorOf(parts));
        });
        const remove = button("remove", "Remove fill", svg("minus"));
        remove.addEventListener("click", () => writeFills(readFills().filter((_each, other) => other !== at)));
        controls.push({
          props: [], element: null,
          update: () => {
            const hidden = rgba(readFills()[at] ?? "transparent")[3] === 0;
            eye.replaceChildren(svg(hidden ? "eyeOff" : "eye"));
            eye.title = hidden ? "Show fill" : "Hide fill";
            eye.setAttribute("aria-label", eye.title);
          },
        });
        // The eye under the header's +, the − under its chevron (properties.css, one grid).
        eye.classList.add("trail-2");
        remove.classList.add("trail-3");
        return make("div", "fill-row trail-row", control(["background-color", "background-image", "fill"], field, () => field.show()), eye, remove);
      }),
    );
    fillControls = controls.slice(before);
    for (const each of fillControls) each.update();
  }
  shapeSection("Fill", () => [fillList], {
    when: ({ drawn }) => drawn !== "line",
    addTitle: "Add fill",
    add: () => {
      const list = readFills();
      // A polygon or star has one fill.
      if (drawnInSvg(data) && list.length) return;
      writeFills(["#D9D9D9", ...list]);
    },
  });

  /* A shape's stroke: a border on a rectangle or an ellipse, the SVG stroke on the others. */
  const strokedIn = (layer) =>
    drawnInSvg(layer)
      ? Boolean(layer.css.stroke) && layer.css.stroke !== "none"
      : layer.css["border-top-style"] !== "none" && Number.parseFloat(layer.css["border-top-width"]) > 0;
  const stroked = () => strokedIn(data);
  const strokeColor = colorField(
    () => (drawnInSvg(data) ? data.css.stroke : data.css["border-top-color"]),
    (color) => send(drawnInSvg(data) ? { stroke: color } : { "border-color": color }),
  );
  const strokeRemove = button("remove trail-3", "Remove stroke", svg("minus"));
  strokeRemove.addEventListener("click", () =>
    send(drawnInSvg(data) ? { stroke: null, "stroke-width": null } : { "border-style": null, "border-width": null, "border-color": null }),
  );
  const strokeSection = shapeSection("Stroke", () => [
    only(() => stroked(), make("div", "fill-row trail-row", control(["border-top-color", "stroke"], strokeColor, () => strokeColor.show()), strokeRemove)),
    only(() => stroked(), typed(["border-top-width", "stroke-width"], {
      name: "Width", pre: "strokeWidth", title: "Stroke width", step: 1, low: 0, clears: false,
      read: (css) => tidy(drawnInSvg(data) ? css["stroke-width"] : css["border-top-width"]),
      write: (text) => {
        const value = Number.parseFloat(text);
        if (!Number.isFinite(value) || value < 0) return null;
        return drawnInSvg(data) ? { "stroke-width": `${value}px` } : { "border-style": "solid", "border-width": `${value}px` };
      },
    })),
  ], {
    open: false,
    addTitle: "Add stroke",
    add: () => {
      if (stroked()) return;
      strokeSection.open = true;
      send(drawnInSvg(data) ? { stroke: "#000000", "stroke-width": "1px" } : { "border-style": "solid", "border-width": "1px", "border-color": "#000000" });
    },
  });
  // A shadow, to start with; + adds a soft one.
  const SOFT_SHADOW = "0px 4px 12px 0px rgba(0, 0, 0, 0.25)";
  const shadowed = (layer) => Boolean(layer.css["box-shadow"]) && layer.css["box-shadow"] !== "none";
  const effectsSection = shapeSection("Effects", () => [only(shadowed, text("box-shadow", { name: "Shadow", hint: SOFT_SHADOW }))], {
    open: false,
    addTitle: "Add a shadow",
    add: () => {
      effectsSection.open = true;
      if (!shadowed(data)) send({ "box-shadow": SOFT_SHADOW });
    },
  });
  // Not in sketches yet: a header only.
  shapeSection("Export", () => [], { open: false, add: null, addTitle: "Export isn't in sketches yet" });

  /*
   * A shape's sections with something in them start open: for several layers, when any of them
   * has it. One folded or opened by hand stays that way until the selection changes.
   */
  const FILLED = {
    "Shape fill": (layer) =>
      drawnInSvg(layer)
        ? Boolean(layer.css.fill) && layer.css.fill !== "none"
        : (Boolean(layer.css["background-color"]) && layer.css["background-color"] !== NO_COLOR) ||
          (Boolean(layer.css["background-image"]) && layer.css["background-image"] !== "none"),
    "Shape stroke": strokedIn,
    "Shape effects": shadowed,
    "Shape export": () => false,
  };
  let selectionKey = "";
  let present = {};
  const foldedBy = new Map(); // a section's key: { selection, open }, as the person left it
  for (const each of sections)
    if (each.title in FILLED)
      each.element.querySelector("summary").addEventListener("click", () => foldedBy.set(each.title, { selection: selectionKey, open: !each.element.open }));

  /* Every color in the selection. Changing one changes it wherever it's used. */
  const palette = make("div", "fields");
  palette.style.padding = "0";
  let paletteFor = "";
  let recoloring = null; // the one being changed, so its row stays put
  function drawPalette() {
    const now = data.colors.map(({ color }) => color).join();
    if (now === paletteFor || (recoloring && picking)) return;
    recoloring = null;
    paletteFor = now;
    palette.replaceChildren(
      ...data.colors.slice(0, 12).map(({ color, count }) => {
        let current = color;
        const field = colorField(() => current, (to, turn) => {
          recoloring = color;
          ask({ type: "recolor", id: data.id, from: color, to, turn });
          current = to;
          field.show();
        });
        field.title = `Used ${count === 1 ? "once" : `${count} times`}`;
        field.show();
        return field;
      }),
    );
    if (!data.colors.length) palette.append(make("p", "empty", "No colors."));
  }
  section("Selection colors", onPage, () => [palette]);

  section("Motion", onPage, () => [
    text("transition-property", { name: "Transition" }),
    line(text("transition-duration", { name: "Duration" }), text("transition-delay", { name: "Delay" })),
    text("transition-timing-function", { name: "Easing" }),
    text("animation-name", { name: "Animation" }),
    line(text("animation-duration", { name: "Duration" }), text("animation-iteration-count", { name: "Times" })),
  ], false);
  section("Interaction", onPage, () => [
    line(
      pick("cursor", ["auto", "default", "pointer", "text", "move", "grab", "grabbing", "crosshair", "not-allowed", "wait", "help", "zoom-in", "zoom-out", "none"], { name: "Pointer" }),
      pick("pointer-events", ["auto", "none"], { name: "Pointer events" }),
    ),
    line(pick("user-select", ["auto", "text", "none", "all"], { name: "Select text" }), pick("scroll-behavior", ["auto", "smooth"], { name: "Scrolling" })),
  ], false);

  /* Everything else, by name. */
  const every = make("div", "fields");
  every.style.padding = "0";
  const filter = make("input");
  filter.placeholder = "Filter, or type gap: 8px";
  filter.spellcheck = false;
  filter.setAttribute("aria-label", "Filter or add CSS");
  const everyRows = new Map();
  const sift = () => {
    const wanted = filter.value.split(":")[0].trim().toLowerCase();
    for (const [name, row] of everyRows) row.hidden = !name.includes(wanted);
  };
  filter.addEventListener("input", sift);
  filter.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      filter.value = "";
      sift();
      filter.blur();
    }
    if (event.key !== "Enter") return;
    const typedIn = /^\s*([\w-]+)\s*:\s*(.+?);?\s*$/.exec(filter.value);
    if (typedIn && CSS.supports(typedIn[1], typedIn[2])) {
      send({ [typedIn[1]]: typedIn[2] });
      filter.value = typedIn[1];
      sift();
    } else if (filter.value.includes(":")) {
      filter.parentElement.classList.add("wrong");
      setTimeout(() => filter.parentElement.classList.remove("wrong"), 600);
    }
  });
  function drawEvery() {
    if (!data.every) return;
    let added = false;
    for (const name of Object.keys(data.every)) {
      if (everyRows.has(name)) continue;
      added = true;
      const row = typed([name], { title: name, read: () => data.every?.[name] ?? "", write: (value) => ({ [name]: value }) });
      const label = make("span", "name", name);
      label.title = name;
      const both = make("div", "named", label, row);
      everyRows.set(name, both);
      every.append(both);
      controls.at(-1).update();
    }
    if (added) sift();
  }
  const all = section("All CSS", onPage, () => [make("div", "field", filter), every], false);
  all.addEventListener("toggle", () => want());

  /* The canvas's shortcuts stay out of a field that's being typed in. */
  panel.addEventListener("keydown", (event) => {
    if (event.target.closest("input, textarea, select") && !event.metaKey && !event.ctrlKey) event.stopPropagation();
  });
  $("undo-all").addEventListener("click", () => data && ask({ type: "undo", id: data.id }));

  const props = [...new Set([...sections.flatMap((each) => each.props), "direction"])].filter((name) => !/^[@#]/.test(name));
  function want() {
    ask({ type: "want", props, every: all.open });
  }
  let order = "";
  /** Puts the sections in this kind of element's order. */
  function arrange(next) {
    const kind = isShape(next) ? "shape" : next.words ? "words" : "box";
    if (kind === order) return;
    order = kind;
    const titles = kind === "shape" ? ORDERS.shape : [...new Set([...ORDERS[kind], ...ORDERS.last])];
    const named = new Map(sections.map((each) => [each.title, each]));
    $("sections").replaceChildren(...titles.flatMap((title) => named.get(title)?.element ?? []));
    named.get("Fill").name.textContent = next.words ? "Background" : "Fill";
    named.get("Stroke").name.textContent = next.words ? "Border" : "Stroke";
    $("sections").scrollTop = 0;
  }
  function show(next) {
    // What's in each of a shape's sections, for any of the layers, before they're merged.
    const layers = next ? [next, ...(next.others ?? [])] : [];
    selectionKey = layers.map((each) => each.id).join(" ");
    present = Object.fromEntries(Object.entries(FILLED).map(([key, has]) => [key, layers.some((each) => isShape(each) && has(each))]));
    // Several layers (a sketch's board): what they share, "Mixed" where they differ.
    if (next?.others?.length) next = window.mergeProperties([next, ...next.others]);
    const other = next?.id !== data?.id || next?.count !== data?.count;
    // A list open for the element before: its choice is for that element.
    if (!next || other) closeList();
    if (!next) {
      closePicker();
      return;
    }
    if (other) {
      // What was being typed belongs to the element before.
      if (panel.contains(document.activeElement)) document.activeElement.blur();
      unlight();
      closePicker();
      recoloring = null;
      shadowCount = -1;
      fillCount = -1;
    }
    data = next;
    arrange(next);
    // A sketch's layer shows its kind's icon, as in Layers (board.js layerIcon).
    const icon = data.drawn && window.sketchBoard && window.mergetrayLayerIcon
      ? [make("span", "kind", window.mergetrayLayerIcon(window.sketchBoard.layerIcon({ kind: data.drawn, layout: data.layout })))]
      : [];
    $("what").replaceChildren(...icon, ...(data.count ? [] : [data.tag]), make("i", "", data.label));
    const changes = data.changed.length;
    $("undo-all").hidden = !changes;
    $("undo-all").lastChild.textContent = `Reset ${changes}`;
    $("fonts").replaceChildren(...data.fonts.map((font) => Object.assign(make("option"), { value: font })));
    updateNamed();
    drawShadows();
    drawFills();
    drawEvery();
    for (const each of [...controls]) {
      each.update();
      each.element?.classList.toggle("changed", each.props.some((prop) => data.changed.includes(prop)));
      // A control with no values of its own (a wrapper, like a four-way's) leaves its fields' Mixed alone.
      if (each.element && each.props.length) showMixed(each.element, each.props.some((prop) => data.mixed?.includes(prop)));
    }
    drawPalette();
    // A shape has its own sections; everything else, the others.
    const shaped = isShape(data);
    for (const each of sections) {
      if (shaped && each.title in FILLED) {
        const chosen = foldedBy.get(each.title);
        each.element.open = chosen?.selection === selectionKey ? chosen.open : present[each.title];
      }
      each.element.hidden = !(each.when(data) && Boolean(each.shape) === shaped);
      each.element.classList.toggle("changed", each.props.some((prop) => data.changed.includes(prop)));
    }
  }
  /**
   * A section in the inspector's own look with one color control, for what
   * isn't an element on the page, such as a sketch's board behind its drafts.
   */
  function colorSection(title, name, get, put) {
    const field = colorField(get, (color) => put(color));
    const row = make("div", "control", make("span", "name", name), field);
    const summary = make("summary", "", make("span", "", title), make("em"), svg("right"));
    const details = make("details", "", summary, make("div", "fields", row));
    details.open = true;
    return { element: details, show: () => field.show(true) };
  }
  /** Opens a section by its title (the frame a Frame selection made shows its Layout). */
  function openSection(title) {
    const found = sections.find((each) => each.title === title);
    if (found) found.element.open = true;
  }
  return { show, want, closePicker, colorSection, eyedrop, openSection };
};

/* Writes what's changed in the inspector into the CSS it comes from. */
window.createCode = ({ ask, headers, stream, page, frame }) => {
  const said = document.getElementById("unwritten");
  const PAUSE = 220; // so dragging a value doesn't write every step
  const books = new Map(); // each rule written to: its changes, and how it was
  const keyOf = ({ sheet, path, index }) => JSON.stringify([sheet, path, index]);
  let selected = null;
  let shared = null; // the rule last written to, when it's for other elements too
  let failed = "";
  const unwritten = new Map();
  const onThisMac = (address) => {
    const host = address && URL.canParse(address) ? new URL(address).hostname : "";
    return /^(.+\.)?localhost$|^127\.0\.0\.1$/.test(host);
  };
  // The page, and the site the frame actually shows it from.
  const local = () => onThisMac(page()) && onThisMac(frame());
  async function post(body, keepalive = false) {
    const answer = await fetch("/styles", {
      method: "POST",
      headers,
      body: JSON.stringify({ streamId: stream(), ...body }),
      keepalive,
    });
    if (!answer.ok) throw Object.assign(new Error(await answer.text()), { answered: true });
    return answer.json();
  }
  /** Tells the page what can be put back. Only a page from this Mac gets the
   * stream's changes; another site in the frame could read them. */
  const tell = () =>
    ask({
      type: "edited",
      rules: local()
        ? [...books.values()].filter(({ changes }) => changes.size).map(({ rule, changes }) => ({ rule, names: [...changes.keys()], values: [...changes.values()] }))
        : [],
    });

  // What was written before this canvas opened, so it can still be put back.
  const opened = (async () => {
    if (!stream()) return;
    try {
      for (const { rule, changes, written } of await post({})) {
        const key = keyOf(rule);
        const before = new Map(changes.map(({ property, value }) => [property, value ?? ""]));
        const book = books.get(key) ?? { rule, changes: new Map() };
        book.changes = new Map([...before, ...book.changes]);
        books.set(key, Object.assign(book, { written }));
      }
      tell();
    } catch {
      // Changes from before can't be put back here. New ones still work.
    }
  })();

  function write(writes, refused = 0) {
    if (refused) failed = "The page's own scripts changed this edit.";
    for (const { name, value, home } of writes) {
      const why = home.why ?? (!stream() || !local() ? "this page isn't from the stream's worktree" : null);
      if (why) {
        if (value === null) unwritten.delete(name);
        else unwritten.set(name, why);
        continue;
      }
      unwritten.delete(name);
      const { sheet, path, index, others, zero } = home;
      const key = keyOf(home);
      const book = books.get(key) ?? { rule: { sheet, path, index, zero: [] }, changes: new Map(), written: null };
      if (value === null && !book.changes.has(name)) continue;
      books.set(key, book);
      book.rule.zero = [...new Set([...(book.rule.zero ?? []), ...zero])];
      if (value === null) book.changes.delete(name);
      else book.changes.set(name, value);
      book.element = selected;
      shared = others > 0 ? { others, name: path.at(-1) } : null;
      clearTimeout(book.timer);
      book.due = true;
      book.timer = setTimeout(() => save(book), PAUSE);
    }
    draw();
  }
  /** What a rule was last asked to have, `null` if nothing, or `undefined` where nothing is written. */
  const asked = (home, name) => (stream() && local() ? (books.get(keyOf(home))?.changes.get(name) ?? null) : undefined);
  /** The request that writes what's changed in `book`. */
  const asking = (book) => ({
    rule: book.rule,
    changes: [...book.changes].map(([property, value]) => ({ property, value: value === "" ? null : value })),
    written: book.written,
  });
  const RETRY = 1000;
  let turns = 0;
  const newTurn = () => `${performance.timeOrigin} ${++turns}`;
  // A reload or a way out ends the pause before a write. Send what's left anyway,
  // to follow the one that's still on its way: the browser has dropped it by now,
  // but it may still be written.
  addEventListener("pagehide", () => {
    for (const book of books.values()) {
      if (!book.due && !book.again && !book.saving) continue;
      clearTimeout(book.timer);
      book.due = book.again = false;
      post({ ...asking(book), after: book.turn }, true).catch(() => {});
    }
  });

  async function save(book) {
    if (book.saving) {
      book.again = true;
      return;
    }
    book.saving = true;
    await opened;
    book.due = false;
    const sent = new Map(book.changes);
    let lost = false;
    try {
      const after = book.turn;
      book.turn = newTurn();
      const { styles, skipped = [] } = await post({ ...asking(book), after, turn: book.turn });
      book.turn = undefined;
      book.written = styles;
      // Someone changed these since; theirs stays, so they're no longer this page's.
      for (const name of skipped) if (book.changes.get(name) === sent.get(name)) book.changes.delete(name);
      if (styles.current === styles.original)
        for (const [name, value] of sent) if (book.changes.get(name) === value) book.changes.delete(name);
      if (!book.changes.size) book.written = null;
      if (book.element === selected) failed = "";
      ask({ type: "wrote" });
      if (!book.again) tell();
    } catch (error) {
      if (book.element === selected) failed = error.message;
      // Without an answer it may have been written or not, so it's still to do.
      if (error.answered) book.turn = undefined;
      else lost = true;
    }
    draw();
    book.saving = false;
    if (lost) {
      book.due = true;
      book.again = false;
      clearTimeout(book.timer);
      book.timer = setTimeout(() => save(book), RETRY);
    } else if (book.again) {
      book.again = false;
      save(book);
    }
  }

  /** Only what the code itself doesn't show: a change that isn't in it, or that reaches further. */
  function draw() {
    const reasons = [...unwritten].map(([name, why]) => `${name.replace(/^[@#]/, "")}: ${why}`);
    const more = reasons.length > 2 ? `; and ${reasons.length - 2} more` : "";
    said.textContent = [
      failed && `Not written. ${failed}`,
      reasons.length && `Only on the page. ${reasons.slice(0, 2).join("; ")}${more}.`,
      shared && `Also changes ${shared.others} other${shared.others === 1 ? "" : "s"} with ${shared.name}.`,
    ]
      .filter(Boolean)
      .join(" ");
    said.hidden = !said.textContent;
  }
  /** Another element is selected: what's shown was for the one before. */
  function about(id) {
    if (id === selected) return;
    selected = id;
    shared = null;
    failed = "";
    unwritten.clear();
    draw();
  }
  /** Writes what's waiting now, rather than after the pause. Says whether
   * anything is still on its way to the file. */
  function flush() {
    for (const book of books.values())
      if (book.due && !book.saving) {
        clearTimeout(book.timer);
        save(book);
      }
    return [...books.values()].some((book) => book.due || book.saving || book.again);
  }
  return { write, asked, about, tell, flush };
};
