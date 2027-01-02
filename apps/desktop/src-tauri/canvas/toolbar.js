// The canvas's tool bar: one dark rounded bar of tool groups, the same on a
// live page (canvas.html: Inspect, Navigate, Hand) and on a sketch's board
// (sketches.js: Move and Hand, Frame, the shapes, Text). A group of several
// tools shows the last one used, with a ▾ that lists them all, each with its
// icon and shortcut. The tool in use is filled.
(() => {
  // 24 × 24, stroked, as the canvas draws its icons.
  const ICONS = {
    move: '<path d="M4.04 4.69a.5.5 0 0 1 .65-.65l16 6.5a.5.5 0 0 1-.06.95l-6.13 1.58a2 2 0 0 0-1.43 1.43l-1.58 6.13a.5.5 0 0 1-.95.06z" />',
    inspect: '<path d="M4.04 4.69a.5.5 0 0 1 .65-.65l16 6.5a.5.5 0 0 1-.06.95l-6.13 1.58a2 2 0 0 0-1.43 1.43l-1.58 6.13a.5.5 0 0 1-.95.06z" />',
    navigate: '<path fill="currentColor" d="M6 2.5v16.2l3.9-3.7 2.5 5.9 2.7-1.15-2.5-5.85H18z" />',
    hand: '<path d="M18 11V6a2 2 0 0 0-4 0M14 10V4a2 2 0 0 0-4 0v2M10 10.5V6a2 2 0 0 0-4 0v8M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-6-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15" />',
    frame: '<path d="M8 3v18M16 3v18M3 8h18M3 16h18" />',
    rect: '<rect x="4" y="4" width="16" height="16" rx="1.5" />',
    line: '<path d="M5 19 19 5" />',
    arrow: '<path d="M5 19 19 5M10 5h9v9" />',
    ellipse: '<circle cx="12" cy="12" r="8" />',
    polygon: '<path d="M12 4 20.5 19h-17z" />',
    star: '<path d="m12 3.5 2.6 5.3 5.9.9-4.25 4.15 1 5.85L12 16.9l-5.25 2.8 1-5.85L3.5 9.7l5.9-.9z" />',
    image: '<rect x="3.5" y="4.5" width="17" height="15" rx="2" /><circle cx="9" cy="10" r="1.6" /><path d="m20.5 16-4.5-4.5-8.5 8" />',
    text: '<path d="M5 6V4.5h14V6M12 4.5v15M9 19.5h6" />',
  };
  const svg = (inner, className = "icon") => `<svg class="${className}" viewBox="0 0 24 24" aria-hidden="true">${inner}</svg>`;
  const TICK = '<svg class="tick" viewBox="0 0 10 10" aria-hidden="true"><path d="M1.5 5.5 4 8l4.5-6" /></svg>';
  const DOWN = '<svg class="down" viewBox="0 0 10 10" aria-hidden="true"><path d="M2.5 4 5 6.5 7.5 4" /></svg>';

  const css = `
    .toolbar { display: flex; align-items: center; gap: 2px; padding: 4px; border-radius: 12px; background: #1f1f22; color: #e9e9ec;
      box-shadow: 0 4px 16px rgb(0 0 0 / 0.25), inset 0 0 0 1px rgb(255 255 255 / 0.06); }
    .toolbar .tool-group { display: flex; align-items: center; }
    .toolbar button { display: grid; place-items: center; min-height: 0; padding: 0; margin: 0; border: 0; border-radius: 7px; background: transparent; color: inherit; cursor: default; }
    .toolbar .tool-main { width: 32px; height: 32px; }
    .toolbar .tool-more { width: 14px; height: 32px; color: rgb(233 233 236 / 0.6); }
    .toolbar button:hover { background: rgb(255 255 255 / 0.08); }
    .toolbar .tool-main[aria-pressed="true"] { background: var(--on, #2f7df6); color: #fff; }
    .toolbar .tool-more[aria-expanded="true"] { background: rgb(255 255 255 / 0.08); color: #fff; }
    .toolbar svg.icon { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; }
    .toolbar svg.down { width: 10px; height: 10px; fill: none; stroke: currentColor; stroke-width: 1.5; }
    .tool-menu { position: fixed; z-index: 20; min-width: 210px; padding: 6px; border-radius: 10px; background: #1f1f22; color: #e9e9ec;
      box-shadow: 0 8px 28px rgb(0 0 0 / 0.35), inset 0 0 0 1px rgb(255 255 255 / 0.08); font: 13px/1.4 system-ui, sans-serif; }
    .tool-menu[hidden] { display: none; }
    .tool-menu button { display: flex; align-items: center; gap: 8px; width: 100%; min-height: 0; height: 30px; padding: 0 10px 0 8px; border: 0; border-radius: 6px;
      background: transparent; color: inherit; font: inherit; text-align: left; cursor: default; }
    .tool-menu button:hover:not(:disabled), .tool-menu button:focus-visible { background: var(--on, #2f7df6); color: #fff; outline: none; }
    .tool-menu button:disabled { opacity: 0.4; }
    .tool-menu span { flex: 1; }
    .tool-menu kbd { font: inherit; color: rgb(233 233 236 / 0.55); }
    .tool-menu button:hover:not(:disabled) kbd { color: rgb(255 255 255 / 0.8); }
    .tool-menu svg.icon { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; }
    .tool-menu svg.tick { width: 10px; height: 10px; fill: none; stroke: currentColor; stroke-width: 1.6; }
    .tool-menu button:not([aria-checked="true"]) .tick { visibility: hidden; }
  `;
  let styled = false;

  /** "⇧⌘K" as what a key press has to be: the key, and its modifiers. */
  function parseKey(key) {
    if (!key) return null;
    return { shift: key.includes("⇧"), meta: key.includes("⌘"), alt: key.includes("⌥"), key: key.replace(/[⇧⌘⌥]/g, "").toLowerCase() };
  }

  /**
   * groups: [{ name, tools: [{ id, name, key?, icon?, disabled? (why, when off) }] }].
   * current(): the tool in use. pick(id): use it.
   */
  window.createToolbar = ({ label, groups, current, pick }) => {
    if (!styled) {
      styled = true;
      const style = document.createElement("style");
      style.textContent = css;
      document.head.append(style);
    }
    const element = document.createElement("div");
    element.className = "toolbar";
    element.setAttribute("role", "toolbar");
    element.setAttribute("aria-label", label);
    const shown = new Map(); // group name: the tool its button shows, the last one used
    const title = (tool) => (tool.key ? `${tool.name} (${tool.key})` : tool.name);
    const parts = groups.map((group) => {
      shown.set(group.name, group.tools.find((tool) => !tool.disabled) ?? group.tools[0]);
      const box = document.createElement("div");
      box.className = "tool-group";
      box.dataset.group = group.name;
      const main = document.createElement("button");
      main.type = "button";
      main.className = "tool-main";
      main.addEventListener("click", () => {
        const tool = shown.get(group.name);
        if (!tool.disabled) pick(tool.id);
      });
      box.append(main);
      let more = null;
      if (group.tools.length > 1) {
        more = document.createElement("button");
        more.type = "button";
        more.className = "tool-more";
        more.innerHTML = DOWN;
        more.setAttribute("aria-haspopup", "menu");
        more.setAttribute("aria-expanded", "false");
        more.setAttribute("aria-label", `${group.name} tools`);
        more.title = `${group.name} tools`;
        more.addEventListener("click", () => (open?.group === group ? close(true) : openMenu(group, more)));
        box.append(more);
      }
      element.append(box);
      return { group, main, more };
    });

    /* The menu of a group's tools, one at a time. */
    const list = document.createElement("div");
    list.className = "tool-menu";
    list.setAttribute("role", "menu");
    list.hidden = true;
    let open = null; // { group, button }
    function openMenu(group, button) {
      close();
      open = { group, button };
      list.setAttribute("aria-label", `${group.name} tools`);
      list.replaceChildren(
        ...group.tools.map((tool) => {
          const item = document.createElement("button");
          item.type = "button";
          item.setAttribute("role", "menuitemradio");
          item.dataset.tool = tool.id;
          item.setAttribute("aria-checked", String(shown.get(group.name) === tool));
          item.disabled = Boolean(tool.disabled);
          item.title = typeof tool.disabled === "string" ? tool.disabled : "";
          item.innerHTML = `${TICK}${svg(ICONS[tool.icon ?? tool.id] ?? "")}<span></span>${tool.key ? "<kbd></kbd>" : ""}`;
          item.querySelector("span").textContent = tool.name;
          if (tool.key) item.querySelector("kbd").textContent = tool.key;
          item.addEventListener("click", () => {
            if (tool.disabled) return;
            close(true);
            shown.set(group.name, tool);
            pick(tool.id);
            update();
          });
          return item;
        }),
      );
      if (!list.isConnected) document.body.append(list);
      list.hidden = false;
      button.setAttribute("aria-expanded", "true");
      // Over the bar when it's low in the window, under it otherwise.
      const at = button.closest(".tool-group").getBoundingClientRect();
      const wide = list.offsetWidth;
      const tall = list.offsetHeight;
      list.style.left = `${Math.max(8, Math.min(at.left, innerWidth - wide - 8))}px`;
      list.style.top = `${at.top > innerHeight / 2 ? at.top - tall - 8 : at.bottom + 8}px`;
      (list.querySelector('[aria-checked="true"]:not(:disabled)') ?? list.querySelector("button:not(:disabled)"))?.focus();
    }
    function close(back = false) {
      if (!open) return;
      const { button } = open;
      open = null;
      list.hidden = true;
      button.setAttribute("aria-expanded", "false");
      if (back) button.focus();
    }
    list.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        return close(true);
      }
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      event.preventDefault();
      const stops = [...list.querySelectorAll("button:not(:disabled)")];
      const next = stops.indexOf(document.activeElement) + (event.key === "ArrowDown" ? 1 : -1);
      stops.at(next % stops.length)?.focus();
    });
    addEventListener(
      "pointerdown",
      ({ target }) => {
        if (open && !list.contains(target) && !open.button.contains(target)) close();
      },
      true,
    );

    /** Shows the tool in use, filled, and each group's last one. */
    function update() {
      const now = current();
      for (const { group, main } of parts) {
        const using = group.tools.find((tool) => tool.id === now);
        if (using) shown.set(group.name, using);
        const tool = shown.get(group.name);
        if (main.dataset.tool !== tool.id) {
          main.dataset.tool = tool.id;
          main.innerHTML = svg(ICONS[tool.icon ?? tool.id] ?? "");
        }
        main.title = title(tool);
        main.setAttribute("aria-label", tool.name);
        main.setAttribute("aria-pressed", String(Boolean(using)));
      }
    }
    /** The tool a key press picks, or null: its key and modifiers must match, and it must be on. */
    function toolFor(event) {
      const pressed = String(event.key ?? "").toLowerCase();
      for (const { group } of parts)
        for (const tool of group.tools) {
          const want = parseKey(tool.key);
          if (!want || want.key !== pressed) continue;
          if (want.shift !== Boolean(event.shiftKey) || want.meta !== Boolean(event.metaKey || event.ctrlKey) || want.alt !== Boolean(event.altKey)) continue;
          return tool.disabled ? null : tool.id;
        }
      return null;
    }
    update();
    return { element, update, close: () => close(), isOpen: () => open !== null, toolFor };
  };
})();
