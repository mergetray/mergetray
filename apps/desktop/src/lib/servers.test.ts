// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";

import type { RepositoryServer } from "../bindings/RepositoryServer";
import type { ServerPreview } from "../bindings/ServerPreview";
import type { ServerState } from "../bindings/ServerState";
import {
  draftsChanged,
  draftsFor,
  emptyDraft,
  rememberedAddressKey,
  selectedServer,
  specsFrom,
} from "./servers";

const server = (id: string, name: string): RepositoryServer => ({
  id,
  name,
  command: `run ${name}`,
  teardownCommand: "",
  url: "",
});
const preview = (id: string, state: ServerState): ServerPreview => ({
  server: server(id, id),
  archived: false,
  state,
});
const stopped: ServerState = { state: "stopped", terminalId: null };
const running: ServerState = {
  state: "running",
  terminalId: "t",
  target: { kind: "url", url: "http://localhost:1/" },
};

describe("selectedServer", () => {
  it("keeps the remembered server while it's listed", () => {
    const servers = [preview("web", stopped), preview("docs", running)];
    expect(selectedServer(servers, "web")?.server.id).toBe("web");
  });

  it("otherwise picks the first one running, then the first one", () => {
    expect(
      selectedServer([preview("web", stopped), preview("docs", running)], "gone")?.server.id,
    ).toBe("docs");
    expect(
      selectedServer([preview("web", stopped), preview("docs", stopped)], null)?.server.id,
    ).toBe("web");
    expect(selectedServer([], null)).toBeUndefined();
  });
});

describe("rememberedAddressKey", () => {
  afterEach(() => {
    localStorage.clear();
  });

  it("moves the stream's one remembered address to its first server, once", () => {
    localStorage.setItem("mergetray.preview-url.s", "http://localhost:1/page");
    expect(rememberedAddressKey("s", "docs", "web")).toBe("mergetray.preview-url.s.docs");
    expect(localStorage.getItem("mergetray.preview-url.s.docs")).toBeNull();
    expect(rememberedAddressKey("s", "web", "web")).toBe("mergetray.preview-url.s.web");
    expect(localStorage.getItem("mergetray.preview-url.s.web")).toBe("http://localhost:1/page");
    expect(localStorage.getItem("mergetray.preview-url.s")).toBeNull();
  });

  it("keeps an address already remembered for the server", () => {
    localStorage.setItem("mergetray.preview-url.s", "http://localhost:1/old");
    localStorage.setItem("mergetray.preview-url.s.web", "http://localhost:1/new");
    rememberedAddressKey("s", "web", "web");
    expect(localStorage.getItem("mergetray.preview-url.s.web")).toBe("http://localhost:1/new");
    expect(localStorage.getItem("mergetray.preview-url.s")).toBeNull();
  });
});

describe("server drafts", () => {
  it("round-trips saved servers into specs that keep their ids", () => {
    const saved = [server("a", "Web app"), server("b", "Docs")];
    const drafts = draftsFor(saved);
    expect(draftsChanged(drafts, saved)).toBe(false);
    expect(specsFrom(drafts)).toEqual([
      { id: "a", name: "Web app", command: "run Web app", teardownCommand: "", url: "" },
      { id: "b", name: "Docs", command: "run Docs", teardownCommand: "", url: "" },
    ]);
  });

  it("notices edits, additions, and removals", () => {
    const saved = [server("a", "Web app")];
    const [first] = draftsFor(saved);
    if (!first) throw new Error("Expected a draft");
    expect(draftsChanged([{ ...first, command: "other" }], saved)).toBe(true);
    expect(draftsChanged([first, emptyDraft()], saved)).toBe(true);
    expect(draftsChanged([], saved)).toBe(true);
    expect(specsFrom([emptyDraft()])).toEqual([
      { id: null, name: "", command: "", teardownCommand: "", url: "" },
    ]);
  });
});
