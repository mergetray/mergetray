import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { publishUpdate, undatedVersions } from "./publish-update.mjs";

test("publish a complete promoted release at its commit URL; reject a mismatched or incomplete build", async () => {
  const root = await mkdtemp(join(tmpdir(), "mt-publish-"));
  const artifact = join(root, "artifact");
  const output = join(root, "site");
  await mkdir(artifact);
  await mkdir(output);
  const target = {
    version: "0.3.42",
    commit: "a".repeat(40),
    updated_at: "2026-10-27T12:00:00Z",
  };
  try {
    await writeFile(
      join(artifact, "release.json"),
      JSON.stringify({
        version: target.version,
        commit: target.commit,
        notes: "Fix a bug.",
      }),
    );
    await writeFile(join(artifact, "MergeTray.app.tar.gz.sig"), "signature");
    await assert.rejects(publishUpdate(artifact, output, target));
    await assert.rejects(readFile(join(output, "latest.json")));
    await writeFile(join(artifact, "MergeTray.app.tar.gz"), "package");
    await publishUpdate(artifact, output, target);
    const manifest = JSON.parse(
      await readFile(join(output, "latest.json"), "utf8"),
    );
    assert.equal(manifest.version, "0.3.42");
    assert.equal(manifest.notes, "## Version 0.3.42 · Oct 27, 2026\n\nFix a bug.");
    await publishUpdate(
      artifact,
      output,
      target,
      {
        ...manifest,
        version: "0.2.99",
        pub_date: "2026-10-20T09:00:00Z",
        notes: "- Earlier 0.2 fix",
      },
      "- Changes since the previous build",
    );
    const history = JSON.parse(
      await readFile(join(output, "latest.json"), "utf8"),
    );
    assert.equal(
      history.notes,
      "## Version 0.3.42 · Oct 27, 2026\n\n- Changes since the previous build\n\n## Version 0.2.99 · Oct 20, 2026\n\n- Earlier 0.2 fix",
    );
    await publishUpdate(artifact, output, target, history);
    assert.equal(
      JSON.parse(await readFile(join(output, "latest.json"), "utf8")).notes,
      history.notes,
    );
    assert.deepEqual(manifest.platforms["darwin-aarch64"], {
      signature: "signature",
      url: `https://mergetray.com/updates/${target.commit}/MergeTray.app.tar.gz`,
    });
    assert.equal(
      await readFile(
        join(output, target.commit, "MergeTray.app.tar.gz"),
        "utf8",
      ),
      "package",
    );
    // Rejects mismatched version or commit.
    await assert.rejects(
      publishUpdate(artifact, output, { ...target, version: "0.3.43" }),
      /identity/,
    );
    await assert.rejects(
      publishUpdate(artifact, output, { ...target, commit: "b".repeat(40) }),
      /identity/,
    );
    // Still supports legacy run shape during transition before the first promotion.
    await publishUpdate(artifact, output, {
      run_number: 42,
      head_sha: target.commit,
      updated_at: target.updated_at,
    });
    await writeFile(
      join(artifact, "release.json"),
      JSON.stringify({
        version: "0.2.42",
        commit: target.commit,
        notes: "Old version line.",
      }),
    );
    await assert.rejects(publishUpdate(artifact, output, target), /identity/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("backfill release dates onto undated version headings without altering dated or unknown entries", async () => {
  const root = await mkdtemp(join(tmpdir(), "mt-publish-dates-"));
  const artifact = join(root, "artifact");
  const output = join(root, "site");
  await mkdir(artifact);
  await mkdir(output);
  const target = {
    version: "0.3.13",
    commit: "b".repeat(40),
    updated_at: "2026-12-29T01:15:33Z",
  };
  try {
    await writeFile(
      join(artifact, "release.json"),
      JSON.stringify({
        version: "0.3.13",
        commit: target.commit,
        notes: "Fallback notes.",
      }),
    );
    await writeFile(join(artifact, "MergeTray.app.tar.gz.sig"), "signature");
    await writeFile(join(artifact, "MergeTray.app.tar.gz"), "package");

    const undatedNotes = [
      "## Version 0.3.13",
      "",
      "- Latest change",
      "",
      "## Version 0.3.12",
      "",
      "- Previous change",
      "",
      "## Version 0.3.11 · Dec 24, 2026",
      "",
      "- Already dated",
      "",
      "## Version 0.2.266",
      "",
      "- Pre-open-source change",
    ].join("\n");

    assert.deepEqual(undatedVersions(undatedNotes), [
      "0.3.13",
      "0.3.12",
      "0.2.266",
    ]);

    const releaseDates = new Map([
      ["0.3.12", "2026-12-25T23:59:36Z"],
      ["0.3.11", "2026-12-24T00:11:18Z"],
    ]);

    await publishUpdate(
      artifact,
      output,
      target,
      {
        version: "0.3.13",
        pub_date: "2026-12-29T01:15:33Z",
        notes: undatedNotes,
      },
      null,
      releaseDates,
    );

    const republished = JSON.parse(
      await readFile(join(output, "latest.json"), "utf8"),
    );
    assert.equal(
      republished.notes,
      [
        "## Version 0.3.13 · Dec 29, 2026",
        "",
        "- Latest change",
        "",
        "## Version 0.3.12 · Dec 25, 2026",
        "",
        "- Previous change",
        "",
        "## Version 0.3.11 · Dec 24, 2026",
        "",
        "- Already dated",
        "",
        "## Version 0.2.266",
        "",
        "- Pre-open-source change",
      ].join("\n"),
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
