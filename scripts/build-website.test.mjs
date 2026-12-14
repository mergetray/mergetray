import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath, pathToFileURL } from "node:url";
import { buildWebsite } from "./build-website.mjs";

const execFileAsync = promisify(execFile);
const repoRoot = fileURLToPath(new URL("../", import.meta.url));
const buildScript = fileURLToPath(
  new URL("./build-website.mjs", import.meta.url),
);

test("local website build succeeds when GH_TOKEN is exported without GITHUB_REPOSITORY", async () => {
  const env = { ...process.env, GH_TOKEN: "local-token-without-repo" };
  delete env.GITHUB_REPOSITORY;
  delete env.PUBLISH_UPDATES;
  delete env.REQUIRE_UPDATE_BUILD;

  const tempDir = await mkdtemp(join(tmpdir(), "mergetray-website-test-"));
  try {
    const output = pathToFileURL(`${tempDir}/`);
    let builtSite = false;
    await buildWebsite({
      env,
      output,
      buildSite: async () => {
        builtSite = true;
      },
    });
    assert.equal(builtSite, true);

    const edge = JSON.parse(
      await readFile(new URL("updates/edge.json", output), "utf8"),
    );
    assert.deepEqual(edge, {
      schemaVersion: 1,
      channel: "edge",
      latest: null,
    });
  } finally {
    await rm(tempDir, { recursive: true, force: true });
  }
});

test("website build fails fast when PUBLISH_UPDATES=true without GH_TOKEN and GITHUB_REPOSITORY", async () => {
  const withoutRepo = {
    ...process.env,
    GH_TOKEN: "token-only",
    PUBLISH_UPDATES: "true",
  };
  delete withoutRepo.GITHUB_REPOSITORY;
  await assert.rejects(
    execFileAsync(process.execPath, [buildScript], {
      cwd: repoRoot,
      env: withoutRepo,
    }),
    /GH_TOKEN and GITHUB_REPOSITORY/,
  );

  const withoutToken = {
    ...process.env,
    GITHUB_REPOSITORY: "owner/repo",
    PUBLISH_UPDATES: "true",
  };
  delete withoutToken.GH_TOKEN;
  await assert.rejects(
    execFileAsync(process.execPath, [buildScript], {
      cwd: repoRoot,
      env: withoutToken,
    }),
    /GH_TOKEN and GITHUB_REPOSITORY/,
  );
});
