// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { PersonaEditor } from "./DingusSettings";
import { SettingsView } from "./SettingsView";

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
    unmount: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

function button(scope: Element | null, label: string): HTMLButtonElement | undefined {
  return [...(scope?.querySelectorAll("button") ?? [])].find(
    (b) => b.textContent?.trim() === label,
  );
}

async function click(target: HTMLButtonElement | undefined) {
  expect(target).toBeDefined();
  await act(async () => {
    target?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

async function type(field: HTMLTextAreaElement, value: string) {
  await act(async () => {
    Reflect.set(HTMLTextAreaElement.prototype, "value", value, field);
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

it("edits, saves, and resets the persona", async () => {
  const { host, unmount } = mount(
    <SettingsView
      tab="dingus"
      onTab={() => undefined}
      onSelectStream={() => undefined}
      onRegisterRepository={() => undefined}
    />,
  );
  const persona = () => host.querySelector('section[aria-labelledby="dingus-persona-heading"]');
  try {
    await vi.waitFor(async () => {
      await settle();
      expect(persona()?.textContent).toContain("Using the default");
    });
    expect(button(persona(), "Reset to default")).toBeUndefined();

    await click(button(persona(), "Edit"));
    const field = persona()?.querySelector("textarea");
    if (!field) throw new Error("no persona field");
    const save = () => button(persona(), "Save");
    // Unchanged or blank text can't be saved.
    expect(save()?.disabled).toBe(true);
    await type(field, "   ");
    expect(save()?.disabled).toBe(true);

    await type(field, "You are Dingus. Be brief.");
    expect(save()?.disabled).toBe(false);
    await click(save());
    await vi.waitFor(async () => {
      await settle();
      expect(persona()?.textContent).toContain("Customized");
    });
    expect(persona()?.querySelector("textarea")).toBeNull();
    expect(persona()?.textContent).toContain("You are Dingus. Be brief.");

    await click(button(persona(), "Reset to default"));
    await vi.waitFor(async () => {
      await settle();
      expect(persona()?.textContent).toContain("Using the default");
    });
    expect(persona()?.textContent).toContain("You are Dingus, the MergeTray Oracle.");
    expect(button(persona(), "Reset to default")).toBeUndefined();
  } finally {
    unmount();
  }
});

it("flags a changed default and shows it on request", async () => {
  const { host, unmount } = mount(
    <PersonaEditor
      persona={{
        text: "My own Dingus.",
        defaultText: "The new default.",
        customized: true,
        defaultChanged: true,
      }}
    />,
  );
  try {
    expect(host.textContent).toContain("The default persona changed since you customized it.");
    expect(host.textContent).not.toContain("The new default.");
    await click(button(host, "View changes"));
    expect(host.textContent).toContain("Current default");
    expect(host.textContent).toContain("The new default.");
    await click(button(host, "Hide changes"));
    expect(host.textContent).not.toContain("The new default.");
  } finally {
    unmount();
  }
});
