import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath, pathToFileURL } from "node:url";
import { buildWebsite, finalizeHtmlPages, writeSitemap } from "./build-website.mjs";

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

test("writeSitemap indexes site and docs pages while excluding demo and 404 pages", async () => {
  const tempDir = await mkdtemp(join(tmpdir(), "mergetray-sitemap-test-"));
  try {
    const output = pathToFileURL(`${tempDir}/`);
    await mkdir(join(tempDir, "updates"), { recursive: true });
    await mkdir(join(tempDir, "docs", "installation"), { recursive: true });
    await mkdir(join(tempDir, "demo"), { recursive: true });
    await writeFile(join(tempDir, "index.html"), "<!doctype html>");
    await writeFile(join(tempDir, "updates", "index.html"), "<!doctype html>");
    await writeFile(join(tempDir, "docs", "index.html"), "<!doctype html>");
    await writeFile(
      join(tempDir, "docs", "installation", "index.html"),
      "<!doctype html>",
    );
    await writeFile(join(tempDir, "docs", "404.html"), "<!doctype html>");
    await writeFile(join(tempDir, "demo", "index.html"), "<!doctype html>");

    await writeSitemap(output);

    const xml = await readFile(join(tempDir, "sitemap.xml"), "utf8");
    const locs = [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1]);
    assert.deepEqual(locs, [
      "https://mergetray.com/",
      "https://mergetray.com/docs/",
      "https://mergetray.com/docs/installation/",
      "https://mergetray.com/updates/",
    ]);
  } finally {
    await rm(tempDir, { recursive: true, force: true });
  }
});

test("finalizeHtmlPages redirects top-level /demo/ visits, marks demo noindex, and skips Plausible in demo", async () => {
  const tempDir = await mkdtemp(join(tmpdir(), "mergetray-html-test-"));
  try {
    const output = pathToFileURL(`${tempDir}/`);
    await mkdir(join(tempDir, "demo"), { recursive: true });
    await mkdir(join(tempDir, "docs"), { recursive: true });
    const sample = `<!doctype html><html><head><title>Test</title><script type="module" src="/app.js"></script></head><body></body></html>`;
    await writeFile(join(tempDir, "index.html"), sample);
    await writeFile(join(tempDir, "docs", "index.html"), sample);
    await writeFile(join(tempDir, "demo", "index.html"), sample);

    await finalizeHtmlPages(output);

    const home = await readFile(join(tempDir, "index.html"), "utf8");
    assert.match(home, /import\("\/plausible\.js"\)/);
    assert.match(home, /fileDownloads:\s*true/);
    assert.match(home, /outboundLinks:\s*true/);
    assert.doesNotMatch(home, /noindex/);
    assert.doesNotMatch(home, /location\.replace/);

    const docs = await readFile(join(tempDir, "docs", "index.html"), "utf8");
    assert.match(docs, /import\("\/plausible\.js"\)/);
    assert.doesNotMatch(docs, /noindex/);

    const demo = await readFile(join(tempDir, "demo", "index.html"), "utf8");
    assert.match(demo, /<meta name="robots" content="noindex" \/>/);
    assert.match(
      demo,
      /<head>\s*<script>if \(window\.self === window\.top\) location\.replace\("\/"\);<\/script>/,
    );
    assert.doesNotMatch(demo, /plausible\.js/);
  } finally {
    await rm(tempDir, { recursive: true, force: true });
  }
});
