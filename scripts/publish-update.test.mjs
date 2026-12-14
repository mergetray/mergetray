import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { publishUpdate } from "./publish-update.mjs";

test("publish a complete release at its commit URL; reject a mismatched or incomplete build", async () => {
  const root = await mkdtemp(join(tmpdir(), "mt-publish-"));
  const artifact = join(root, "artifact");
  const output = join(root, "site");
  await mkdir(artifact);
  await mkdir(output);
  const run = {
    run_number: 42,
    head_sha: "a".repeat(40),
    updated_at: "2026-10-27T12:00:00Z",
  };
  try {
    await writeFile(
      join(artifact, "release.json"),
      JSON.stringify({
        version: "0.3.42",
        commit: run.head_sha,
        notes: "Fix a bug.",
      }),
    );
    await writeFile(join(artifact, "MergeTray.app.tar.gz.sig"), "signature");
    await assert.rejects(publishUpdate(artifact, output, run));
    await assert.rejects(readFile(join(output, "latest.json")));
    await writeFile(join(artifact, "MergeTray.app.tar.gz"), "package");
    await publishUpdate(artifact, output, run);
    const manifest = JSON.parse(
      await readFile(join(output, "latest.json"), "utf8"),
    );
    assert.equal(manifest.version, "0.3.42");
    assert.equal(manifest.notes, "## Version 0.3.42\n\nFix a bug.");
    await publishUpdate(
      artifact,
      output,
      run,
      {
        ...manifest,
        version: "0.2.99",
        notes: "- Earlier 0.2 fix",
      },
      "- Changes since the previous build",
    );
    const history = JSON.parse(
      await readFile(join(output, "latest.json"), "utf8"),
    );
    assert.equal(
      history.notes,
      "## Version 0.3.42\n\n- Changes since the previous build\n\n## Version 0.2.99\n\n- Earlier 0.2 fix",
    );
    await publishUpdate(artifact, output, run, history);
    assert.equal(
      JSON.parse(await readFile(join(output, "latest.json"), "utf8")).notes,
      history.notes,
    );
    assert.deepEqual(manifest.platforms["darwin-aarch64"], {
      signature: "signature",
      url: `https://mergetray.com/updates/${run.head_sha}/MergeTray.app.tar.gz`,
    });
    assert.equal(
      await readFile(
        join(output, run.head_sha, "MergeTray.app.tar.gz"),
        "utf8",
      ),
      "package",
    );
    await assert.rejects(
      publishUpdate(artifact, output, { ...run, run_number: 43 }),
      /identity/,
    );
    await writeFile(
      join(artifact, "release.json"),
      JSON.stringify({
        version: "0.2.42",
        commit: run.head_sha,
        notes: "Old version line.",
      }),
    );
    await assert.rejects(publishUpdate(artifact, output, run), /identity/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
