import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { CHIME_FILES } from "./chimes";

const desktop = resolve(import.meta.dirname, "../../..");

/** The app's content security policy, as each directive's sources. */
function appPolicy(): Map<string, string[]> {
  const config: unknown = JSON.parse(
    readFileSync(resolve(desktop, "src-tauri/tauri.conf.json"), "utf8"),
  );
  const csp =
    typeof config === "object" &&
    config !== null &&
    "app" in config &&
    typeof config.app === "object" &&
    config.app !== null &&
    "security" in config.app &&
    typeof config.app.security === "object" &&
    config.app.security !== null &&
    "csp" in config.app.security &&
    typeof config.app.security.csp === "string"
      ? config.app.security.csp
      : "";
  const policy = new Map<string, string[]>();
  for (const directive of csp.split(";")) {
    const [name, ...sources] = directive.trim().split(/\s+/);
    if (name !== undefined && name !== "") policy.set(name, sources);
  }
  return policy;
}

describe("chime files", () => {
  it('include the mic\'s two and "got it"', () => {
    expect(Object.keys(CHIME_FILES).sort()).toEqual(["gotIt", "off", "on"]);
  });

  it("are bundled with the interface", () => {
    for (const path of Object.values(CHIME_FILES)) {
      expect(existsSync(resolve(desktop, "public", path.replace(/^\//, "")))).toBe(true);
    }
  });

  // They're fetched from the app's own origin, which `connect-src` governs; without
  // 'self' the native app refuses the fetch ("Load failed") and the chimes are silent.
  it("can be fetched under the app's content security policy", () => {
    const policy = appPolicy();
    const connect = policy.get("connect-src") ?? policy.get("default-src") ?? [];
    expect(connect).toContain("'self'");
  });
});
