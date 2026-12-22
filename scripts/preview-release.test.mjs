import { test } from "node:test";
import assert from "node:assert/strict";
import {
  assertPublishable,
  previewManifest,
  previewVersion,
} from "./preview-release.mjs";

test("a preview comes after every stable build started so far and before the next", () => {
  assert.equal(previewVersion(9, 4), "0.3.10-preview.4");
  assert.throws(() => previewVersion(undefined, 4), /stable build/);
  assert.throws(() => previewVersion(9, Number.NaN), /run number/);
});

test("a rerun of an old preview cannot replace newer code", () => {
  assertPublishable({ run: 4, published: null, stableStatus: "ahead" });
  assertPublishable({
    run: 5,
    published: "0.3.10-preview.4",
    stableStatus: "identical",
  });
  // Retrying a run that failed after publishing.
  assertPublishable({
    run: 5,
    published: "0.3.10-preview.5",
    stableStatus: "ahead",
  });
  assert.throws(
    () =>
      assertPublishable({
        run: 4,
        published: "0.3.10-preview.5",
        stableStatus: "ahead",
      }),
    /newer preview/,
  );
  for (const stableStatus of ["behind", "diverged"]) {
    assert.throws(
      () => assertPublishable({ run: 6, published: null, stableStatus }),
      /stable build/,
    );
  }
  assert.throws(
    () =>
      assertPublishable({ run: 6, published: "junk", stableStatus: "ahead" }),
    /published preview/,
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
