// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { DingusSkin } from "../bindings/DingusSkin";
import { SkinDescriptionEditor, SkinMaker } from "./DingusSkinSettings";
import { SettingsView } from "./SettingsView";

// The preview runs skins in workers, which this DOM doesn't have.
vi.mock("./SkinPreview", () => ({ SkinPreview: () => null }));

const SOURCE = "export default function skin(context) { return {}; }";
const PICTURE = "data:image/png;base64,AAAA";

async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
}

function mount(node: ReactNode) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(<QueryClientProvider client={client}>{node}</QueryClientProvider>);
  });
  return {
    host,
    client,
    unmount: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

function button(scope: Element | null, label: string): HTMLButtonElement | undefined {
  return [...(scope?.querySelectorAll("button") ?? [])].find((b) => b.textContent.trim() === label);
}

async function saveSkin(name: string): Promise<DingusSkin> {
  const outcome = await backend.dispatch({
    type: "save_dingus_skin",
    skinId: null,
    name,
    description: "A paperclip with big eyes",
    source: SOURCE,
    picture: PICTURE,
  });
  if (outcome.type !== "dingus_skin_saved") throw new Error(outcome.type);
  return outcome.skin;
}

afterEach(async () => {
  await backend.dispatch({ type: "use_dingus_skin", skinId: null });
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("names the assistant after the skin in use, and after renames, live", async () => {
  const hippy = await saveSkin("Hippy");
  const { host, client, unmount } = mount(
    <SettingsView
      tab="dingus"
      onTab={() => undefined}
      onSelectStream={() => undefined}
      onRegisterRepository={() => undefined}
    />,
  );
  const tab = () => host.querySelector('[role="tab"][aria-selected="true"]')?.textContent.trim();
  const refresh = async () => {
    await act(async () => {
      await client.invalidateQueries();
    });
    await settle();
  };
  try {
    await vi.waitFor(async () => {
      await settle();
      expect(host.textContent).toContain("What Dingus is told");
    });
    expect(tab()).toBe("Dingus");

    await backend.dispatch({ type: "use_dingus_skin", skinId: hippy.id });
    await refresh();
    expect(tab()).toBe("Hippy");
    expect(host.textContent).toContain("What Hippy is told");
    expect(host.textContent).toContain("Who Hippy is and how Hippy uses judgment.");
    expect(host.textContent).not.toMatch(/\bhe\b|\bhim\b/);

    await backend.dispatch({ type: "rename_dingus_skin", skinId: hippy.id, name: "Clippy" });
    await refresh();
    expect(tab()).toBe("Clippy");

    await backend.dispatch({ type: "use_dingus_skin", skinId: null });
    await refresh();
    expect(tab()).toBe("Dingus");
  } finally {
    unmount();
  }
});

it("stays open and says why when a saved skin can't be put in use", async () => {
  const skin = await saveSkin("Orb");
  const real = backend.dispatch.bind(backend);
  let refuse = true;
  const dispatch = vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    if (action.type === "use_dingus_skin" && refuse) {
      refuse = false;
      return Promise.reject(new Error("Couldn't switch skins."));
    }
    return real(action);
  });
  const onDone = vi.fn();
  const { host, unmount } = mount(<SkinMaker base={skin} onDone={onDone} />);
  try {
    await act(async () => {
      button(host, "Save and use")?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await vi.waitFor(() => {
      expect(host.textContent).toContain("Couldn't switch skins.");
    });
    expect(onDone).not.toHaveBeenCalled();

    // Trying again uses the skin it saved, rather than saving another.
    await act(async () => {
      button(host, "Save and use")?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await vi.waitFor(() => {
      expect(onDone).toHaveBeenCalledTimes(1);
    });
    const saves = dispatch.mock.calls.filter(([action]) => action.type === "save_dingus_skin");
    expect(saves.map(([action]) => action.type === "save_dingus_skin" && action.skinId)).toEqual([
      skin.id,
      skin.id,
    ]);
    expect((await backend.dingusSkins()).active).toBe(skin.id);
  } finally {
    unmount();
  }
});

it("edits a skin's description without writing a new skin", async () => {
  const skin = await saveSkin("Orb");
  const dispatch = vi.spyOn(backend, "dispatch");
  const generate = vi.spyOn(backend, "generateDingusSkin");
  const onDone = vi.fn();
  const { host, unmount } = mount(<SkinDescriptionEditor skin={skin} onDone={onDone} />);
  try {
    const field = host.querySelector("textarea");
    if (!field) throw new Error("no description field");
    expect(field.value).toBe("A paperclip with big eyes");
    const save = () => button(host, "Save");
    expect(save()?.disabled).toBe(true);
    await act(async () => {
      Reflect.set(HTMLTextAreaElement.prototype, "value", "A paperclip that waves", field);
      field.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(save()?.disabled).toBe(false);
    await act(async () => {
      save()?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await vi.waitFor(() => {
      expect(onDone).toHaveBeenCalled();
    });
    expect(dispatch).toHaveBeenCalledWith({
      type: "describe_dingus_skin",
      skinId: skin.id,
      description: "A paperclip that waves",
    });
    expect(generate).not.toHaveBeenCalled();
    const saved = (await backend.dingusSkins()).skins.find((candidate) => candidate.id === skin.id);
    expect(saved?.description).toBe("A paperclip that waves");
    expect(saved?.source).toBe(SOURCE);
  } finally {
    unmount();
  }
});
