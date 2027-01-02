// The eyedropper: a color from anywhere in the canvas, picked with MergeTray's own loupe.
// The app takes a snapshot of the canvas view as it is on screen, at the screen's own pixels
// (preview_canvas.rs, POST /snapshot); the loupe magnifies the pixels around the pointer, and
// a click picks the one in the middle. Esc picks nothing, and the arrows nudge a pixel.
(() => {
  const SIZE = 11; // pixels across the loupe's grid
  const CELL = 9; // each drawn this many px square
  const KEY = typeof window.mergetrayCanvasKey === "string" ? window.mergetrayCanvasKey : null;

  /** The snapshot's pixel under a point on the page, the snapshot `scale` times the page's size. */
  const devicePixel = (x, y, scale) => ({ x: Math.floor(x * scale), y: Math.floor(y * scale) });
  /** A pixel's [red, green, blue], or null outside the snapshot. */
  function pixelAt(image, x, y) {
    if (x < 0 || y < 0 || x >= image.width || y >= image.height) return null;
    const at = (y * image.width + x) * 4;
    return [image.data[at], image.data[at + 1], image.data[at + 2]];
  }
  /** The `size` × `size` pixels centered on (x, y), rows top first. */
  function grid(image, x, y, size = SIZE) {
    const half = Math.floor(size / 2);
    const rows = [];
    for (let down = -half; down <= half; down++) {
      const row = [];
      for (let across = -half; across <= half; across++) row.push(pixelAt(image, x + across, y + down));
      rows.push(row);
    }
    return rows;
  }
  const rgbText = ([red, green, blue]) => `RGB ${red} ${green} ${blue}`;
  const hexOf = (rgb) => `#${rgb.map((part) => part.toString(16).padStart(2, "0")).join("").toUpperCase()}`;

  /** The canvas view as it's on screen, from the app: its pixels, to sample. */
  async function readSnapshot() {
    // Two frames first, so what was just put away (the color picker) is out of the picture.
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const answer = await fetch("/snapshot", { method: "POST", headers: { "X-Canvas": "1", "X-Canvas-Key": KEY ?? "" } });
    const text = await answer.text();
    if (!answer.ok) throw new Error(text || `The app answered ${answer.status}.`);
    const picture = new Image();
    picture.src = `data:image/png;base64,${text}`;
    await picture.decode();
    const board = document.createElement("canvas");
    board.width = picture.naturalWidth;
    board.height = picture.naturalHeight;
    const context = board.getContext("2d", { willReadFrequently: true });
    context.drawImage(picture, 0, 0);
    return context.getImageData(0, 0, board.width, board.height);
  }

  const css = `
    .eyedropper-cover { position: fixed; inset: 0; z-index: 2147483600; cursor: crosshair; }
    .eyedropper-loupe { position: fixed; z-index: 2147483601; display: flex; align-items: center; gap: 10px; padding: 8px 12px 8px 8px; border-radius: 10px;
      background: #1f1f22; color: #e9e9ec; box-shadow: 0 8px 28px rgb(0 0 0 / 0.35), inset 0 0 0 1px rgb(255 255 255 / 0.08);
      font: 12px/1.35 system-ui, sans-serif; pointer-events: none; white-space: nowrap; }
    .eyedropper-loupe .pixels { position: relative; display: grid; grid-template-columns: repeat(${SIZE}, ${CELL}px); grid-auto-rows: ${CELL}px; gap: 1px;
      padding: 1px; border-radius: 6px; overflow: hidden; background: rgb(255 255 255 / 0.14); }
    .eyedropper-loupe .pixels i { display: block; }
    /* The pixel picked: a small black square in a white one. */
    .eyedropper-loupe .pixels i.middle { outline: 1px solid #000; box-shadow: 0 0 0 2px #fff; position: relative; z-index: 1; }
    .eyedropper-loupe .swatch { width: 22px; height: 22px; border-radius: 5px; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.2); }
    .eyedropper-loupe .hex { color: rgb(233 233 236 / 0.6); }
  `;
  let styled = false;

  /**
   * Picks a color: a hex like "#D9D9D9", or null when it's called off. `snapshot` reads the
   * pixels (the app's, unless a test gives its own); without one, the web view's own
   * EyeDropper is used where there is one.
   */
  async function pick({ snapshot = readSnapshot } = {}) {
    let image;
    try {
      image = await snapshot();
    } catch (caught) {
      if (typeof window.EyeDropper === "function") {
        try {
          return ((await new window.EyeDropper().open())?.sRGBHex ?? "").toUpperCase() || null;
        } catch {
          return null;
        }
      }
      throw caught;
    }
    if (!styled) {
      styled = true;
      document.head.append(Object.assign(document.createElement("style"), { textContent: css }));
    }
    const scale = image.width / Math.max(1, innerWidth);
    const cover = Object.assign(document.createElement("div"), { className: "eyedropper-cover" });
    const loupe = Object.assign(document.createElement("div"), { className: "eyedropper-loupe" });
    const pixels = Object.assign(document.createElement("div"), { className: "pixels" });
    const cells = Array.from({ length: SIZE * SIZE }, (_, at) => {
      const cell = document.createElement("i");
      if (at === Math.floor((SIZE * SIZE) / 2)) cell.className = "middle";
      return cell;
    });
    pixels.append(...cells);
    const swatch = Object.assign(document.createElement("span"), { className: "swatch" });
    const value = Object.assign(document.createElement("div"), { className: "value" });
    const hex = Object.assign(document.createElement("div"), { className: "hex" });
    const words = document.createElement("div");
    words.append(value, hex);
    loupe.append(pixels, swatch, words);
    document.body.append(cover, loupe);
    let point = devicePixel(innerWidth / 2, innerHeight / 2, scale);
    let pointer = { x: innerWidth / 2, y: innerHeight / 2 };
    let color = null;
    const show = () => {
      const rows = grid(image, point.x, point.y);
      rows.flat().forEach((rgb, at) => (cells[at].style.background = rgb ? `rgb(${rgb.join(" ")})` : "transparent"));
      color = pixelAt(image, point.x, point.y);
      swatch.style.background = color ? `rgb(${color.join(" ")})` : "transparent";
      value.textContent = color ? rgbText(color) : "Outside";
      hex.textContent = color ? hexOf(color) : "";
      loupe.title = color ? hexOf(color) : "";
      // To the lower right of the pointer, or the other way near an edge.
      const wide = loupe.offsetWidth || 220;
      const tall = loupe.offsetHeight || 120;
      const left = pointer.x + 18 + wide > innerWidth ? pointer.x - 18 - wide : pointer.x + 18;
      const top = pointer.y + 18 + tall > innerHeight ? pointer.y - 18 - tall : pointer.y + 18;
      loupe.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
    };
    show();
    return new Promise((resolve) => {
      const done = (picked) => {
        cover.remove();
        loupe.remove();
        removeEventListener("keydown", keys, true);
        resolve(picked);
      };
      const keys = (event) => {
        // The canvas's own keys wait while a color's being picked.
        event.preventDefault();
        event.stopImmediatePropagation();
        if (event.key === "Escape") return done(null);
        if (event.key === "Enter") return done(color ? hexOf(color) : null);
        const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
        if (!by) return;
        point = { x: point.x + by[0], y: point.y + by[1] };
        show();
      };
      addEventListener("keydown", keys, true);
      cover.addEventListener("pointermove", (event) => {
        pointer = { x: event.clientX, y: event.clientY };
        point = devicePixel(event.clientX, event.clientY, scale);
        show();
      });
      cover.addEventListener("pointerdown", (event) => {
        event.preventDefault();
        event.stopPropagation();
        if (event.button !== 0) return done(null);
        done(color ? hexOf(color) : null);
      });
      cover.addEventListener("contextmenu", (event) => event.preventDefault());
    });
  }

  window.mergetrayEyedropper = { pick, grid, devicePixel, pixelAt, rgbText, hexOf, readSnapshot };
})();
