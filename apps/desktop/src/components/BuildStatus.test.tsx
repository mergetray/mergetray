// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BuildInfo } from "../bindings/BuildInfo";
import type { UpdateChannel } from "../bindings/UpdateChannel";
import type { UpdateStatus } from "../bindings/UpdateStatus";

const mockBackend = vi.hoisted((): { kind: "mock" | "tauri" } => ({ kind: "tauri" }));
const mockDiagnostics = vi.hoisted((): { data: { build: BuildInfo } | undefined } => ({
  data: undefined,
}));
const mockUpdateStatus = vi.hoisted((): { data: UpdateStatus | undefined } => ({
  data: undefined,
}));

vi.mock("../api", () => ({
  backend: mockBackend,
}));

vi.mock("../api/queries", () => ({
  useDiagnostics: () => mockDiagnostics,
  useAppUpdateStatus: () => mockUpdateStatus,
}));

import { BuildStatus } from "./BuildStatus";

function renderStatus(updateChannel: UpdateChannel) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(<BuildStatus updateChannel={updateChannel} />);
  });
  return {
    host,
    cleanup() {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

function diagnosticsFor(
  kind: "dev" | "release",
  commit: string | null = null,
): { build: BuildInfo } {
  return {
    build: { kind, commit },
  };
}

function updateStatusFor(currentVersion: string | null): UpdateStatus {
  return {
    configured: true,
    currentVersion,
    phase: "idle",
    update: null,
    error: null,
    downloadedBytes: 0,
    totalBytes: null,
    runningTerminals: 0,
    runningStreams: 0,
  };
}

afterEach(() => {
  mockBackend.kind = "tauri";
  mockDiagnostics.data = undefined;
  mockUpdateStatus.data = undefined;
});

describe("BuildStatus", () => {
  it("shows a Preview tag next to a release version only when on the preview channel", () => {
    mockDiagnostics.data = diagnosticsFor("release", "abcdef123456");
    mockUpdateStatus.data = updateStatusFor("0.3.15");

    const stable = renderStatus("stable");
    try {
      expect(stable.host.textContent).toContain("Version 0.3.15");
      expect(stable.host.querySelector(".status-preview-tag")).toBeNull();
    } finally {
      stable.cleanup();
    }

    const preview = renderStatus("preview");
    try {
      expect(preview.host.textContent).toContain("Version 0.3.15");
      const tag = preview.host.querySelector(".status-preview-tag");
      expect(tag?.textContent).toBe("Preview");
    } finally {
      preview.cleanup();
    }
  });

  it("shows Release with the Preview tag when currentVersion is absent", () => {
    mockDiagnostics.data = diagnosticsFor("release");
    mockUpdateStatus.data = updateStatusFor(null);

    const preview = renderStatus("preview");
    try {
      expect(preview.host.textContent).toContain("Release");
      expect(preview.host.querySelector(".status-preview-tag")?.textContent).toBe("Preview");
    } finally {
      preview.cleanup();
    }
  });

  it("shows the Preview tag next to dev and browser preview statuses when on the preview channel", () => {
    mockDiagnostics.data = diagnosticsFor("dev");
    const devPreview = renderStatus("preview");
    try {
      expect(devPreview.host.textContent).toContain("Dev build");
      expect(devPreview.host.querySelector(".status-preview-tag")?.textContent).toBe("Preview");
    } finally {
      devPreview.cleanup();
    }

    mockBackend.kind = "mock";
    const mockStable = renderStatus("stable");
    try {
      expect(mockStable.host.textContent).toContain("Browser preview");
      expect(mockStable.host.querySelector(".status-preview-tag")).toBeNull();
    } finally {
      mockStable.cleanup();
    }

    const mockPreview = renderStatus("preview");
    try {
      expect(mockPreview.host.textContent).toContain("Browser preview");
      expect(mockPreview.host.querySelector(".status-preview-tag")?.textContent).toBe("Preview");
    } finally {
      mockPreview.cleanup();
    }
  });
});
