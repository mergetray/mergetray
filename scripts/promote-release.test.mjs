import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  compareSemver,
  normalizeTargetVersion,
  preparePromotedUpdate,
  selectPreviewForPromotion,
  verifyMinisignSignature,
} from "./promote-release.mjs";

function makeMinisignFixture({ prehashed = false } = {}) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const spki = publicKey.export({ type: "spki", format: "der" });
  const rawPub = spki.subarray(spki.length - 32);
  const keyId = Buffer.from("0102030405060708", "hex");

  const pubBytes = Buffer.concat([Buffer.from("Ed", "ascii"), keyId, rawPub]);
  const pubText = `untrusted comment: minisign public key: test\n${pubBytes.toString("base64")}\n`;
  const pubkeyBase64 = Buffer.from(pubText, "utf8").toString("base64");

  function signBytes(data, trustedComment = "timestamp:1700000000\tfile:MergeTray.app.tar.gz") {
    const alg = prehashed ? "ED" : "Ed";
    const payload = prehashed
      ? createHash("blake2b512").update(data).digest()
      : data;
    const sig = sign(null, payload, privateKey);
    const sigBlock = Buffer.concat([Buffer.from(alg, "ascii"), keyId, sig]);
    const globalSig = sign(
      null,
      Buffer.concat([sig, Buffer.from(trustedComment, "utf8")]),
      privateKey,
    );
    const sigText = [
      "untrusted comment: signature from test key",
      sigBlock.toString("base64"),
      `trusted comment: ${trustedComment}`,
      globalSig.toString("base64"),
      "",
    ].join("\n");
    return Buffer.from(sigText, "utf8").toString("base64");
  }

  return { pubkeyBase64, signBytes };
}

test("normalizeTargetVersion accepts blank or clean 0.3.N versions and rejects legacy -preview versions", () => {
  assert.equal(normalizeTargetVersion(""), null);
  assert.equal(normalizeTargetVersion("   "), null);
  assert.equal(normalizeTargetVersion(undefined), null);
  assert.equal(normalizeTargetVersion("0.3.15"), "0.3.15");
  assert.equal(normalizeTargetVersion(" v0.3.15 "), "0.3.15");
  assert.throws(
    () => normalizeTargetVersion("0.3.14-preview.3"),
    /legacy -preview/,
  );
  assert.throws(() => normalizeTargetVersion("0.4.1"), /0\.3\.N/);
  assert.throws(() => normalizeTargetVersion("not-a-version"), /0\.3\.N/);
});

test("compareSemver orders clean releases above prereleases and compares numeric components", () => {
  assert.ok(compareSemver("0.3.15", "0.3.14") > 0);
  assert.ok(compareSemver("0.3.14", "0.3.14-preview.9") > 0);
  assert.ok(compareSemver("0.3.14-preview.10", "0.3.14-preview.9") > 0);
  assert.equal(compareSemver("0.3.15", "0.3.15"), 0);
  assert.ok(compareSemver("0.3.13", "0.3.15") < 0);
  assert.ok(compareSemver("0.3.1", "0.2.266") > 0);
});

test("verifyMinisignSignature validates both legacy (Ed) and prehashed (ED) Tauri signatures and rejects tampering", () => {
  const payload = Buffer.from("signed MergeTray archive bytes");
  for (const prehashed of [false, true]) {
    const { pubkeyBase64, signBytes } = makeMinisignFixture({ prehashed });
    const sig = signBytes(payload);
    assert.doesNotThrow(() => verifyMinisignSignature(pubkeyBase64, sig, payload));
    assert.throws(
      () =>
        verifyMinisignSignature(
          pubkeyBase64,
          sig,
          Buffer.from("tampered archive bytes"),
        ),
      /signature verification failed/i,
    );
    const other = makeMinisignFixture({ prehashed });
    assert.throws(
      () => verifyMinisignSignature(other.pubkeyBase64, sig, payload),
      /signature verification failed|key ID/i,
    );
  }
});

test("selectPreviewForPromotion chooses latest or explicit preview, verifies provenance, and blocks downgrades", async (t) => {
  const commit15 = "a".repeat(40);
  const commit16 = "b".repeat(40);
  let feedVersion = "0.3.16";
  let latestStableTag = "v0.3.14";
  let existingTags = new Set(["v0.3.14"]);
  let compareStatus = "ahead";
  let previewRuns = [
    { id: 202, run_number: 22, head_sha: commit16 },
    { id: 201, run_number: 21, head_sha: commit15 },
  ];
  let artifactsByRun = {
    202: [{ name: "MergeTray-preview-0.3.16", expired: false }],
    201: [{ name: "MergeTray-preview-0.3.15", expired: false }],
  };

  t.mock.method(globalThis, "fetch", async (url) => {
    if (url.endsWith("/releases/download/preview/latest.json")) {
      return feedVersion
        ? Response.json({ version: feedVersion })
        : new Response("", { status: 404 });
    }
    if (url.endsWith("/releases/latest")) {
      return latestStableTag
        ? Response.json({ tag_name: latestStableTag })
        : new Response("", { status: 404 });
    }
    const tagMatch = /\/releases\/tags\/([^/?]+)$/.exec(url);
    if (tagMatch) {
      return existingTags.has(tagMatch[1])
        ? Response.json({ tag_name: tagMatch[1], draft: false })
        : new Response("", { status: 404 });
    }
    if (url.includes("/actions/workflows/preview-macos.yml/runs")) {
      return Response.json({ workflow_runs: previewRuns });
    }
    const artifactMatch = /\/actions\/runs\/(\d+)\/artifacts/.exec(url);
    if (artifactMatch) {
      return Response.json({
        artifacts: artifactsByRun[Number(artifactMatch[1])] ?? [],
      });
    }
    if (url.includes("/compare/")) {
      return Response.json({ status: compareStatus });
    }
    throw new Error(`Unexpected URL: ${url}`);
  });

  // Default (blank target) promotes the latest published preview.
  const latest = await selectPreviewForPromotion({
    repository: "mergetray/mergetray",
    token: "fixture",
    targetVersion: "",
  });
  assert.deepEqual(latest, {
    version: "0.3.16",
    commit: commit16,
    previewRunId: 202,
    previewRunNumber: 22,
    artifactName: "MergeTray-preview-0.3.16",
    stableTag: "v0.3.14",
  });

  // Explicit earlier unpromoted preview can also be selected.
  const earlier = await selectPreviewForPromotion({
    repository: "mergetray/mergetray",
    token: "fixture",
    targetVersion: "0.3.15",
  });
  assert.deepEqual(earlier, {
    version: "0.3.15",
    commit: commit15,
    previewRunId: 201,
    previewRunNumber: 21,
    artifactName: "MergeTray-preview-0.3.15",
    stableTag: "v0.3.14",
  });

  // Rejects promoting a version already published as a release.
  existingTags.add("v0.3.16");
  await assert.rejects(
    selectPreviewForPromotion({
      repository: "mergetray/mergetray",
      token: "fixture",
      targetVersion: "0.3.16",
    }),
    /already published/,
  );
  existingTags.delete("v0.3.16");

  // Rejects promoting a version <= latest stable.
  latestStableTag = "v0.3.16";
  await assert.rejects(
    selectPreviewForPromotion({
      repository: "mergetray/mergetray",
      token: "fixture",
      targetVersion: "0.3.15",
    }),
    /not newer than the latest stable release/,
  );
  latestStableTag = "v0.3.14";

  // Rejects promoting a commit behind stable.
  compareStatus = "behind";
  await assert.rejects(
    selectPreviewForPromotion({
      repository: "mergetray/mergetray",
      token: "fixture",
      targetVersion: "0.3.16",
    }),
    /older than|behind|diverged/i,
  );
  compareStatus = "ahead";

  // Rejects expired or missing preview artifacts.
  artifactsByRun[202] = [{ name: "MergeTray-preview-0.3.16", expired: true }];
  await assert.rejects(
    selectPreviewForPromotion({
      repository: "mergetray/mergetray",
      token: "fixture",
      targetVersion: "0.3.16",
    }),
    /unexpired preview build artifact/,
  );
  artifactsByRun[202] = [{ name: "MergeTray-preview-0.3.16", expired: false }];

  // Rejects legacy -preview feed version when defaulting to latest preview.
  feedVersion = "0.3.14-preview.8";
  await assert.rejects(
    selectPreviewForPromotion({
      repository: "mergetray/mergetray",
      token: "fixture",
      targetVersion: "",
    }),
    /legacy -preview/,
  );

  // Works on a fresh repo with no prior stable release.
  feedVersion = "0.3.16";
  latestStableTag = null;
  existingTags = new Set();
  const firstRelease = await selectPreviewForPromotion({
    repository: "mergetray/mergetray",
    token: "fixture",
    targetVersion: "",
  });
  assert.equal(firstRelease.stableTag, null);
  assert.equal(firstRelease.version, "0.3.16");
});

test("preparePromotedUpdate verifies metadata and minisign signature before writing update package", async () => {
  const root = await mkdtemp(join(tmpdir(), "mt-promote-"));
  const artifactDir = join(root, "artifact");
  const outputDir = join(root, "output");
  await mkdir(artifactDir);
  await mkdir(outputDir);

  const commit = "c".repeat(40);
  const archiveBytes = Buffer.from("tar.gz archive contents");
  const { pubkeyBase64, signBytes } = makeMinisignFixture({ prehashed: true });
  const signature = signBytes(archiveBytes);

  try {
    await writeFile(join(artifactDir, "MergeTray.app.tar.gz"), archiveBytes);
    await writeFile(join(artifactDir, "MergeTray.app.tar.gz.sig"), `${signature}\n`);
    await writeFile(
      join(artifactDir, "release.json"),
      JSON.stringify({
        version: "0.3.16",
        commit,
        previewRunId: 202,
        previewRunNumber: 22,
        notes: "Fallback notes.",
      }),
    );

    const prepared = await preparePromotedUpdate({
      artifactDir,
      outputDir,
      expectedVersion: "0.3.16",
      expectedCommit: commit,
      expectedPreviewRunId: 202,
      pubkeyBase64,
      notes: "- Shipped feature X",
      promotedAt: "2026-12-31T12:00:00Z",
    });

    assert.equal(prepared.version, "0.3.16");
    assert.equal(prepared.commit, commit);
    assert.equal(prepared.notes, "- Shipped feature X");
    assert.equal(
      (await readFile(join(outputDir, "MergeTray.app.tar.gz"))).toString(),
      "tar.gz archive contents",
    );
    assert.equal(
      (await readFile(join(outputDir, "MergeTray.app.tar.gz.sig"), "utf8")).trim(),
      signature,
    );
    const writtenRelease = JSON.parse(
      await readFile(join(outputDir, "release.json"), "utf8"),
    );
    assert.equal(writtenRelease.version, "0.3.16");
    assert.equal(writtenRelease.commit, commit);
    assert.equal(writtenRelease.previewRunId, 202);
    assert.equal(writtenRelease.notes, "- Shipped feature X");

    // Rejects mismatched commit or run ID.
    await assert.rejects(
      preparePromotedUpdate({
        artifactDir,
        outputDir,
        expectedVersion: "0.3.16",
        expectedCommit: "d".repeat(40),
        expectedPreviewRunId: 202,
        pubkeyBase64,
      }),
      /identity/,
    );
    await assert.rejects(
      preparePromotedUpdate({
        artifactDir,
        outputDir,
        expectedVersion: "0.3.16",
        expectedCommit: commit,
        expectedPreviewRunId: 999,
        pubkeyBase64,
      }),
      /identity/,
    );

    // Rejects tampered archive.
    await writeFile(join(artifactDir, "MergeTray.app.tar.gz"), "corrupted");
    await assert.rejects(
      preparePromotedUpdate({
        artifactDir,
        outputDir,
        expectedVersion: "0.3.16",
        expectedCommit: commit,
        expectedPreviewRunId: 202,
        pubkeyBase64,
      }),
      /signature verification failed/i,
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
