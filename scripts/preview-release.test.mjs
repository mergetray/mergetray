import { test } from "node:test";
import assert from "node:assert/strict";
import {
  assertPublishable,
  previewManifest,
  previewVersion,
  resolvePreviewVersion,
} from "./preview-release.mjs";

test("preview versions start at 1 for each target release and increment within it", () => {
  assert.equal(previewVersion(9, null), "0.3.10-preview.1");
  assert.equal(previewVersion(13, "0.3.13-preview.8"), "0.3.14-preview.1");
  assert.equal(previewVersion(1, "0.2.100-preview.4"), "0.3.2-preview.1");
  assert.equal(previewVersion(13, "0.3.14-preview.1"), "0.3.14-preview.2");
  assert.equal(previewVersion(12, "0.3.13-preview.8"), "0.3.13-preview.9");
  assert.throws(
    () => previewVersion(12, "0.3.14-preview.1"),
    /newer preview/,
  );
  assert.throws(
    () => previewVersion(12, "0.4.0-preview.1"),
    /newer preview/,
  );
  assert.throws(() => previewVersion(undefined, null), /stable build/);
  assert.throws(() => previewVersion(-1, null), /stable build/);
  assert.throws(() => previewVersion(9, "junk"), /published preview/);
  assert.throws(() => previewVersion(9, undefined), /published preview/);
});

test("a rerun of an old preview cannot replace newer code", () => {
  assertPublishable({
    run: 1,
    latestCompletedRun: null,
    published: null,
    stableStatus: "ahead",
  });
  assertPublishable({
    run: 9,
    latestCompletedRun: 8,
    published: "0.3.13-preview.8",
    stableStatus: "identical",
  });
  // Retrying the latest run after it failed during publish.
  assertPublishable({
    run: 9,
    latestCompletedRun: 9,
    published: "0.3.14-preview.1",
    stableStatus: "ahead",
  });
  assert.throws(
    () =>
      assertPublishable({
        run: 8,
        latestCompletedRun: 9,
        published: "0.3.14-preview.1",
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
      /stable build/,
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
    /published preview/,
  );
});

test("resolvePreviewVersion resets to 1 after a new stable build and blocks old reruns", async (t) => {
  const stableSha = "a".repeat(40);
  const headSha = "b".repeat(40);
  let stableRun = 13;
  let completedPreviewRuns = [{ run_number: 8 }];
  let feedResponse = () => Response.json({ version: "0.3.13-preview.8" });
  const requests = [];

  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    if (url.includes("build-macos.yml/runs")) {
      return Response.json({
        workflow_runs: [{ run_number: stableRun, head_sha: stableSha }],
      });
    }
    if (url.includes(`compare/${stableSha}...${headSha}`)) {
      return Response.json({ status: "ahead" });
    }
    if (url.includes("preview-macos.yml/runs")) {
      return Response.json({ workflow_runs: completedPreviewRuns });
    }
    if (url.endsWith("/latest.json")) {
      return feedResponse();
    }
    throw new Error(`Unexpected URL: ${url}`);
  });

  // First preview after 0.3.13 resets from 0.3.13-preview.8 to 0.3.14-preview.1.
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "9",
      token: "fixture",
    }),
    "0.3.14-preview.1",
  );
  assert.ok(
    requests.some((url) =>
      url.endsWith(
        "/actions/workflows/preview-macos.yml/runs?branch=main&status=completed&per_page=1",
      ),
    ),
  );

  // Next preview on the same stable release increments to 0.3.14-preview.2.
  completedPreviewRuns = [{ run_number: 9 }];
  feedResponse = () => Response.json({ version: "0.3.14-preview.1" });
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "10",
      token: "fixture",
    }),
    "0.3.14-preview.2",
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

  // First preview ever (404 feed, no completed preview runs) starts at 1.
  stableRun = 9;
  completedPreviewRuns = [];
  feedResponse = () => new Response("", { status: 404 });
  assert.equal(
    await resolvePreviewVersion({
      repository: "mergetray/mergetray",
      commit: headSha,
      runNumber: "1",
      token: "fixture",
    }),
    "0.3.10-preview.1",
  );
});

test("the preview feed points at its own package", () => {
  const manifest = previewManifest({
    repository: "mergetray/mergetray",
    version: "0.3.10-preview.4",
    signature: " signature\n",
    notes: "- Fix a bug.",
    date: "2026-12-22T12:00:00Z",
  });
  assert.deepEqual(manifest, {
    version: "0.3.10-preview.4",
    notes: "## Version 0.3.10-preview.4\n\n- Fix a bug.",
    pub_date: "2026-12-22T12:00:00Z",
    platforms: {
      "darwin-aarch64": {
        signature: "signature",
        url: "https://github.com/mergetray/mergetray/releases/download/preview/MergeTray-0.3.10-preview.4.app.tar.gz",
      },
    },
  });
  assert.throws(
    () =>
      previewManifest({
        repository: "mergetray/mergetray",
        version: "0.3.10-preview.4",
        signature: "\n",
        notes: "",
        date: "",
      }),
    /signature/,
  );
});
