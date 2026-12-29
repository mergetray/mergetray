// The screens the canvas has shown, which its Screens section lists: each
// route once, in the order it was first opened, without its # part. Only the
// app's own pages count, not the design system's component pages
// (/mergetray/…, from the repo's .mergetray/) or the canvas's own. Each goes
// by its title, or by a name made from its path.
globalThis.createPages = ({ canvas }) => {
  const MOST = 30;
  const routes = [];
  const titles = new Map(); // by route, the latest title its page had
  const isLibrary = (pathname) => pathname === "/mergetray" || pathname.startsWith("/mergetray/");
  /** The route an address shows, or null when it isn't one of the app's pages. */
  const routeOf = (address) => {
    let url;
    try {
      url = new URL(address);
    } catch {
      return null;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    if (url.origin === canvas || isLibrary(url.pathname)) return null;
    url.hash = "";
    return url.href;
  };
  // What sites put between a page's own title and their name.
  const SEPARATORS = [" · ", " | ", " - ", " – ", " — ", " : "];
  /** The site's name at the end of `title`, with what separates it: " · Space Sprockets". */
  const suffixOf = (title) => {
    let found = "";
    for (const separator of SEPARATORS) {
      const at = title.lastIndexOf(separator);
      if (at > 0 && title.length - at > found.length) found = title.slice(at);
    }
    return found;
  };
  const words = (segment) => {
    let text = segment;
    try {
      text = decodeURIComponent(segment);
    } catch {
      // Not encoded the way it says; shown as it is.
    }
    text = text.replace(/(.)\.[a-z0-9]{1,5}$/i, "$1").replace(/[-_+]+/g, " ").trim();
    return text.charAt(0).toUpperCase() + text.slice(1);
  };
  const isId = (segment) => /^\d+$/.test(segment) || /^[0-9a-f]{8}(-?[0-9a-f]{4}){3}-?[0-9a-f]{12}$/i.test(segment) || /^[0-9a-f]{16,}$/i.test(segment);
  /** A name for a route without a usable title, from its path: "/" is Home, /settings/billing is Billing. */
  const nameFromPath = (route) => {
    const segments = new URL(route).pathname.split("/").filter(Boolean);
    const last = segments.at(-1);
    if (last === undefined) return "Home";
    if (!isId(last)) return words(last) || last;
    // An id says little on its own: the kind of thing it is, and a short id.
    const kind = segments.at(-2);
    const id = /^\d+$/.test(last) ? last : last.slice(0, 8);
    return kind === undefined ? id : `${words(kind)} ${id}`;
  };
  return {
    routeOf,
    visit(address) {
      const route = routeOf(address);
      if (!route || routes.includes(route)) return;
      routes.push(route);
      if (routes.length > MOST) titles.delete(routes.shift());
    },
    titled(address, title) {
      const route = routeOf(address);
      if (route && routes.includes(route)) titles.set(route, String(title ?? "").trim());
    },
    list: () => [...routes],
    /**
     * Each route with what to call it: its title, less the site's name its
     * titles share, or, without a title that tells it apart, a name made
     * from its path (Home for "/"). `path` is for its tooltip; `detail`, the
     * path again, only where two or more names are the same. Paths on
     * another site than `current`'s (or the first route's) carry the host.
     */
    named(current) {
      const home = routeOf(current ?? "") ?? routes[0];
      const here = home ? new URL(home).origin : "";
      const pathOf = (route) => {
        const url = new URL(route);
        const path = url.pathname + url.search;
        return url.origin === here ? path : `${url.host}${path}`;
      };
      const suffixes = new Map();
      for (const route of routes) {
        const suffix = suffixOf(titles.get(route) ?? "");
        if (suffix) suffixes.set(suffix, (suffixes.get(suffix) ?? 0) + 1);
      }
      const shortened = routes.map((route) => {
        const title = titles.get(route) ?? "";
        const suffix = suffixOf(title);
        return (suffixes.get(suffix) ?? 0) > 1 ? title.slice(0, -suffix.length).trim() : title;
      });
      const named = routes.map((route, index) => {
        const title = shortened[index] ?? "";
        const shared = title && shortened.filter((each) => each === title).length > 1;
        return { route, name: !title || shared ? nameFromPath(route) : title, path: pathOf(route) };
      });
      // The path shows under a name only where names are still the same.
      return named.map((entry) => ({
        ...entry,
        detail: named.filter(({ name }) => name === entry.name).length > 1 ? entry.path : null,
      }));
    },
    /** The page at `address`, for the Screen section: its name as Screens has it, and its path. */
    screen(address) {
      const route = routeOf(address);
      if (!route) return null;
      const listed = this.named(address).find((entry) => entry.route === route);
      return { name: listed?.name ?? nameFromPath(route), path: new URL(route).pathname };
    },
  };
};
