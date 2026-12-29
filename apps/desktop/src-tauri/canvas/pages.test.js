import { describe, expect, it } from "vitest";
import "./pages.js";

const canvas = "http://127.0.0.1:4821";
const pagesAfter = (...addresses) => {
  const pages = globalThis.createPages({ canvas });
  for (const address of addresses) pages.visit(address);
  return pages.list();
};

describe("the pages the canvas has shown", () => {
  it("lists each route once, in the order it was first opened, without its # part", () => {
    expect(
      pagesAfter(
        "http://localhost:3000/",
        "http://localhost:3000/pricing#plans",
        "http://localhost:3000/",
        "http://localhost:3000/library?tab=ui",
      ),
    ).toEqual(["http://localhost:3000/", "http://localhost:3000/pricing", "http://localhost:3000/library?tab=ui"]);
  });

  it("leaves out the design system's component pages", () => {
    expect(
      pagesAfter(
        "http://localhost:3000/",
        "http://localhost:3000/mergetray/button/default",
        "http://localhost:3000/mergetray",
        "http://localhost:3000/mergetray/library.json",
      ),
    ).toEqual(["http://localhost:3000/"]);
  });

  it("keeps an app's own route that only starts the same way", () => {
    expect(pagesAfter("http://localhost:3000/mergetray-news")).toEqual(["http://localhost:3000/mergetray-news"]);
  });

  it("leaves out the canvas's own pages and anything that isn't a web page", () => {
    expect(
      pagesAfter(`${canvas}/specimen?component=Button`, "about:blank", "data:text/html,hi", "not an address", ""),
    ).toEqual([]);
  });

  it("keeps the latest thirty", () => {
    const routes = Array.from({ length: 35 }, (_, n) => `http://localhost:3000/${n}`);
    const listed = pagesAfter(...routes);
    expect(listed).toHaveLength(30);
    expect(listed[0]).toBe("http://localhost:3000/5");
  });

  it("names a route as the canvas shows it", () => {
    const pages = globalThis.createPages({ canvas });
    expect(pages.routeOf("http://localhost:3000/pricing#plans")).toBe("http://localhost:3000/pricing");
    expect(pages.routeOf("http://localhost:3000/mergetray/button/default")).toBeNull();
  });
});

describe("what each screen is called", () => {
  const named = (...visits) => {
    const pages = globalThis.createPages({ canvas });
    for (const [address, title] of visits) {
      pages.visit(address);
      if (title !== undefined) pages.titled(address, title);
    }
    return pages.named().map(({ name, detail }) => [name, detail]);
  };

  it("goes by its title alone, with its path kept for the tooltip", () => {
    const pages = globalThis.createPages({ canvas });
    pages.visit("http://localhost:3000/pricing?plan=team");
    pages.titled("http://localhost:3000/pricing?plan=team", "Pricing");
    expect(pages.named()).toEqual([
      { route: "http://localhost:3000/pricing?plan=team", name: "Pricing", path: "/pricing?plan=team", detail: null },
    ]);
  });

  it("goes by a name made from its path when it has no title", () => {
    expect(
      named(
        ["http://localhost:3000/"],
        ["http://localhost:3000/pricing", "  "],
        ["http://localhost:3000/settings/billing"],
        ["http://localhost:3000/release-notes?tab=ui"],
        ["http://localhost:3000/docs/getting_started.html"],
        ["http://localhost:3000/orders/10234"],
        ["http://localhost:3000/teams/3f2a9c1e-8b7d-4e21-9a6f-0c5d2b1e7a44/"],
        ["http://localhost:3000/caf%C3%A9"],
      ),
    ).toEqual([
      ["Home", null],
      ["Pricing", null],
      ["Billing", null],
      ["Release notes", null],
      ["Getting started", null],
      ["Orders 10234", null],
      ["Teams 3f2a9c1e", null],
      ["Café", null],
    ]);
  });

  it("leaves out the site's name that every title shares", () => {
    expect(
      named(
        ["http://localhost:3000/", "Mission operations · Space Sprockets"],
        ["http://localhost:3000/library", "Component library · Space Sprockets"],
        ["http://localhost:3000/pricing", "Pricing | Space Sprockets"],
      ),
    ).toEqual([
      ["Mission operations", null],
      ["Component library", null],
      ["Pricing | Space Sprockets", null],
    ]);
  });

  it("goes by a name made from its path when its title doesn't tell it apart", () => {
    expect(
      named(
        ["http://localhost:3000/", "Space Sprockets"],
        ["http://localhost:3000/pricing", "Space Sprockets"],
        ["http://localhost:3000/faq", "FAQ"],
      ),
    ).toEqual([
      ["Home", null],
      ["Pricing", null],
      ["FAQ", null],
    ]);
  });

  it("shows the path under the names that are still the same, and only those", () => {
    expect(
      named(
        ["http://localhost:3000/settings/billing"],
        ["http://localhost:3000/admin/billing"],
        ["http://localhost:3000/plans", "Billing"],
        ["http://localhost:3000/"],
      ),
    ).toEqual([
      ["Billing", "/settings/billing"],
      ["Billing", "/admin/billing"],
      ["Billing", "/plans"],
      ["Home", null],
    ]);
  });

  it("keeps the latest title for a route, and gives another site's route its host", () => {
    const pages = globalThis.createPages({ canvas });
    for (const [address, title] of [
      ["http://localhost:3000/docs", "Loading…"],
      ["http://localhost:3000/docs#install", "Docs"],
      ["http://localhost:4000/", "Admin"],
    ]) {
      pages.visit(address);
      pages.titled(address, title);
    }
    expect(pages.named().map(({ name, path }) => [name, path])).toEqual([
      ["Docs", "/docs"],
      ["Admin", "localhost:4000/"],
    ]);
  });

  it("ignores titles for what it doesn't list", () => {
    const pages = globalThis.createPages({ canvas });
    pages.titled("http://localhost:3000/mergetray/button/default", "Button");
    expect(pages.named()).toEqual([]);
  });
});

describe("the page on the canvas, for the Screen section", () => {
  it("names it as Screens does, with its path", () => {
    const pages = globalThis.createPages({ canvas });
    pages.visit("http://localhost:3000/");
    pages.visit("http://localhost:3000/settings/billing?tab=plans#seats");
    pages.titled("http://localhost:3000/", "Space Sprockets · Mission operations");
    expect(pages.screen("http://localhost:3000/")).toEqual({ name: "Space Sprockets · Mission operations", path: "/" });
    expect(pages.screen("http://localhost:3000/settings/billing?tab=plans#seats")).toEqual({
      name: "Billing",
      path: "/settings/billing",
    });
  });

  it("has nothing for the canvas's own pages or an address that isn't a page", () => {
    const pages = globalThis.createPages({ canvas });
    expect(pages.screen(`${canvas}/`)).toBe(null);
    expect(pages.screen("not an address")).toBe(null);
  });

  it("names a page not yet listed from its path", () => {
    expect(globalThis.createPages({ canvas }).screen("http://localhost:3000/pricing")).toEqual({ name: "Pricing", path: "/pricing" });
  });
});
