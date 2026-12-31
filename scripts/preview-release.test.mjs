import { test } from "node:test";
import assert from "node:assert/strict";
import {
  assertPublishable,
  nextPreviewVersion,
  previewManifest,
  resolvePreviewVersion,
} from "./preview-release.mjs";

test("preview versions are clean monotonic 0.3.N versions above both stable and published preview", () => {
  assert.equal(nextPreviewVersion(null, null), "0.3.1");
  assert.equal(nextPreviewVersion("0.3.13", null), "0.3.14");
  assert.equal(nextPreviewVersion("0.3.13", "0.3.13-preview.8"), "0.3.14");
  assert.equal(nextPreviewVersion("0.3.13", "0.3.14-preview.8"), "0.3.15");
  assert.equal(nextPreviewVersion("0.3.13", "0.3.15"), "0.3.16");
  assert.equal(nextPreviewVersion("0.3.16", "0.3.16"), "0.3.17");
  // Promoting an earlier preview (0.3.15) while 0.3.17 is already on preview still advances past 0.3.17.
  assert.equal(nextPreviewVersion("0.3.15", "0.3.17"), "0.3.18");
  // Upgrading from the 0.2.x line starts cleanly at 0.3.1.
  assert.equal(nextPreviewVersion("0.2.266", "0.2.267-preview.4"), "0.3.1");
  assert.equal(nextPreviewVersion("0.2.266", null), "0.3.1");
  // Higher release lines or malformed versions are rejected.
  assert.throws(() => nextPreviewVersion("0.4.0", null), /release line/);
  assert.throws(
    () => nextPreviewVersion("0.3.13", "0.4.0-preview.1"),
    /release line/,
  );
  assert.throws(() => nextPreviewVersion("0.3.13", "0.4.0"), /release line/);
  assert.throws(() => nextPreviewVersion("junk", null), /stable version/);
  assert.throws(() => nextPreviewVersion("0.3.13", "junk"), /preview version/);
  assert.throws(
    () => nextPreviewVersion("0.3.13", undefined),
    /preview version/,
  );
});

test("a rerun of an old preview cannot replace newer code", () => {
  assertPublishable({
    run: 1,
    latestCompletedRun: null,
    published: null,
    stableStatus: null,
  });
  assertPublishable({
    run: 1,
    latestCompletedRun: null,
    published: null,
    stableStatus: "ahead",
  });
  assertPublishable({
    run: 9,
    latestCompletedRun: 8,
    published: "0.3.14",
    stableStatus: "identical",
  });
  // Retrying the latest run after it failed during publish.
  assertPublishable({
    run: 9,
    latestCompletedRun: 9,
    published: "0.3.14",
    stableStatus: "ahead",
  });
  assert.throws(
    () =>
      assertPublishable({
        run: 8,
        latestCompletedRun: 9,
        published: "0.3.15",
        stableStatus: "ahead",
      }),
    /newer preview/,
  );
  assert.throws(
    () =>
      assertPublishable({
        run: 1,
        latestCompletedRun: 2,
        published: null,
        stableStatus: "ahead",
      }),
    /newer preview/,
  );
  for (const stableStatus of ["behind", "diverged"]) {
    assert.throws(
      () =>
        assertPublishable({
          run: 6,
          latestCompletedRun: 5,
          published: null,
          stableStatus,
        }),
      /stable release/,
    );
  }
  for (const run of [Number.NaN, 0, -1]) {
    assert.throws(
      () =>
        assertPublishable({
          run,
          latestCompletedRun: null,
          published: null,
          stableStatus: "ahead",
        }),
      /run number/,
    );
  }
  assert.throws(
    () =>
      assertPublishable({
        run: 6,
        latestCompletedRun: 5,
        published: "junk",
        stableStatus: "ahead",
      }),
    /preview version/,
  );
});

test("resolvePreviewVersion advances past latest stable and preview releases and blocks old reruns", async (t) => {
  const headSha = "b".repeat(40);
  let latestRelease = () => Response.json({ tag_name: "v0.3.13" });
  let compareStatus = "ahead";
  let completedPreviewRuns = [{ run_number: 8 }];
  let feedResponse = () => Response.json({ version: "0.3.14-preview.8" });
  const requests = [];

  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    if (url.endsWith("/releases/latest")) {
      return latestRelease();
    }
    if (url.includes(`/compare/v0.3.13...${headSha}`)) {
      return Response.json({ status: compareStatus });
    }
    if (url.includes("preview-macos.yml/runs")) {
      return Response.json({ workflow_runs: completedPreviewRuns });
    }
    if (url.endsWith("/latest.json")) {
      return feedResponse();
    }
    throw new Error(`Unexpected URL: ${url}`);
  });

  // Transition from legacy 0.3.14-preview.8 (with stable v0.3.13) advances cleanly to 0.3.15.
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "9",
      token: "fixture",
    }),
    "0.3.15",
  );
  assert.ok(
    requests.some((url) =>
      url.endsWith(
        "/actions/workflows/preview-macos.yml/runs?branch=main&status=completed&per_page=1",
      ),
    ),
  );

  // Next preview advances to 0.3.16.
  completedPreviewRuns = [{ run_number: 9 }];
  feedResponse = () => Response.json({ version: "0.3.15" });
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "10",
      token: "fixture",
    }),
    "0.3.16",
  );

  // Rerunning an older preview run is rejected.
  await assert.rejects(
    resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "8",
      token: "fixture",
    }),
    /newer preview/,
  );

  // A commit behind the latest stable release is rejected.
  compareStatus = "behind";
  await assert.rejects(
    resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "10",
      token: "fixture",
    }),
    /stable release/,
  );
  compareStatus = "ahead";

  // Empty run number is rejected instead of coercing to 0.
  await assert.rejects(
    resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "",
      token: "fixture",
    }),
    /run number/,
  );

  // Fresh repo with neither a stable release nor a preview feed starts at 0.3.1.
  latestRelease = () => new Response("", { status: 404 });
  completedPreviewRuns = [];
  feedResponse = () => new Response("", { status: 404 });
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "1",
      token: "fixture",
    }),
    "0.3.1",
  );
});

test("the preview feed points at its own package", () => {
  const manifest = previewManifest({
    repository: "mergetray/mergetray",
    version: "0.3.15",
    signature: " signature\n",
    notes: "- Fix a bug.",
    date: "2026-12-22T12:00:00Z",
  });
  assert.deepEqual(manifest, {
    version: "0.3.15",
    notes: "## Version 0.3.15\n\n- Fix a bug.",
    pub_date: "2026-12-22T12:00:00Z",
    platforms: {
      "darwin-aarch64": {
        signature: "signature",
        url: "https://github.com/mergetray/mergetray/releases/download/preview/MergeTray-0.3.15.app.tar.gz",
      },
    },
  });
  assert.throws(
    () =>
      previewManifest({
        repository: "mergetray/mergetray",
        version: "0.3.15",
        signature: "\n",
        notes: "",
        date: "",
      }),
    /signature/,
  );
});
