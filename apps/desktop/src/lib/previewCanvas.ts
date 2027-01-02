function isLoopback(host: string): boolean {
  return host === "localhost" || host === "127.0.0.1" || host.endsWith(".localhost");
}

function parsed(text: string): URL | null {
  try {
    return new URL(text);
  } catch {
    return null;
  }
}

/**
 * The address of the canvas showing `page`. It uses the page's own host name
 * when that's this Mac, so the browser treats the two as one site and the
 * page keeps its sign-in cookies. Style changes go to the worktree of `stream`.
 * `look` is how it was left (see `canvasLook`), or "" to start fresh.
 */
export function canvasAddress(port: number, page: string, look: string, stream: string): string {
  const host = parsed(page)?.hostname ?? "";
  const query = new URLSearchParams(look);
  query.set("page", page);
  query.set("stream", stream);
  return `http://${isLoopback(host) ? host : "127.0.0.1"}:${String(port)}/#${query.toString()}`;
}

/** What's after the `#` of a canvas address, or `null` when it isn't the canvas on `port`. */
function canvasState(address: string, port: number): URLSearchParams | null {
  const url = parsed(address);
  if (url?.protocol !== "http:" || !isLoopback(url.hostname) || url.port !== String(port))
    return null;
  return new URLSearchParams(url.hash.slice(1));
}

/** The page a canvas address shows, or `null` when it isn't the canvas on `port`. */
export function canvasPage(address: string, port: number): string | null {
  const page = parsed(canvasState(address, port)?.get("page") ?? "");
  return page?.protocol === "http:" || page?.protocol === "https:" ? page.href : null;
}

/**
 * How the canvas shows its page: the size, the zoom, and so on. Only the
 * canvas knows what's in it. `null` when it isn't the canvas on `port`.
 */
export function canvasLook(address: string, port: number): string | null {
  const look = canvasState(address, port);
  look?.delete("page");
  look?.delete("stream");
  return look?.toString() ?? null;
}

/**
 * The page to open on `url`'s server: the one last shown there (`last`), so
 * the Design tab opens where it was left, or the server's own address.
 */
export function resumedPage(last: string | null, url: string): string {
  const page = parsed(last ?? "");
  const server = parsed(url);
  if (!page || !server || (page.protocol !== "http:" && page.protocol !== "https:")) return url;
  return page.origin === server.origin ? page.href : url;
}

/** The Inspect tool's arrow, the same as in `src-tauri/canvas/canvas.html`. */
const INSPECT_CURSOR = `-webkit-image-set(url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='48' height='48' viewBox='0 0 24 24' stroke-linejoin='round'%3E%3Cpath d='M4.04 4.69a.5.5 0 0 1 .65-.65l16 6.5a.5.5 0 0 1-.06.95l-6.13 1.58a2 2 0 0 0-1.43 1.43l-1.58 6.13a.5.5 0 0 1-.95.06z' fill='%23fff' stroke='%23fff' stroke-width='4'/%3E%3Cpath d='M4.04 4.69a.5.5 0 0 1 .65-.65l16 6.5a.5.5 0 0 1-.06.95l-6.13 1.58a2 2 0 0 0-1.43 1.43l-1.58 6.13a.5.5 0 0 1-.95.06z' fill='%23fff' stroke='%23111' stroke-width='1.8'/%3E%3C/svg%3E") 2x) 4 4, default`;

/** The CSS cursor for the pointer the canvas says it shows. */
export function canvasCursor(name: string): string {
  return name === "inspect" ? INSPECT_CURSOR : name;
}
