import { describe, expect, it } from "vitest";

import type { NotificationStatus } from "../bindings/NotificationStatus";
import { notificationProblem } from "./notificationHealth";

const allowed: NotificationStatus = {
  permission: "allowed",
  banners: true,
  sounds: true,
  lastError: null,
  logPath: "/Users/someone/Library/Logs/MergeTray/MergeTray.log",
};

describe("notificationProblem", () => {
  it("says nothing when macOS shows banners and plays sounds", () => {
    expect(notificationProblem(allowed, true)).toBeNull();
  });

  it("offers to ask macOS when it hasn't been asked", () => {
    expect(notificationProblem({ ...allowed, permission: "not_asked" }, true)).toEqual({
      message: "MergeTray hasn't asked macOS for permission yet.",
      fix: "ask",
    });
  });

  it("points to System Settings when macOS turned them off or keeps them quiet", () => {
    expect(notificationProblem({ ...allowed, permission: "denied" }, true)?.fix).toBe(
      "open_settings",
    );
    expect(notificationProblem({ ...allowed, permission: "quiet" }, true)?.fix).toBe(
      "open_settings",
    );
    expect(notificationProblem({ ...allowed, banners: false }, true)).toEqual({
      message: "macOS is set to show no banners for MergeTray.",
      fix: "open_settings",
    });
  });

  it("flags macOS sounds only when MergeTray should play one", () => {
    expect(notificationProblem({ ...allowed, sounds: false }, true)?.fix).toBe("open_settings");
    expect(notificationProblem({ ...allowed, sounds: false }, false)).toBeNull();
  });

  it("puts the live permission ahead of the last failure", () => {
    expect(
      notificationProblem({ ...allowed, permission: "denied", lastError: "macOS said no" }, true),
    ).toEqual({
      message: "macOS has notifications turned off for MergeTray.",
      fix: "open_settings",
    });
  });

  it("shows the last failure as macOS reported it", () => {
    expect(notificationProblem({ ...allowed, lastError: "macOS said no" }, true)).toEqual({
      message: "macOS said no",
      fix: null,
    });
    expect(
      notificationProblem(
        { ...allowed, permission: "unavailable", lastError: "Not an app bundle." },
        true,
      ),
    ).toEqual({ message: "Not an app bundle.", fix: null });
  });
});
