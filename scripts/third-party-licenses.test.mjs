import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import {
  formatThirdPartyLicenses,
  normalizeLicenseText,
} from "./generate-third-party-licenses.mjs";

const execFileAsync = promisify(execFile);
const repoRoot = fileURLToPath(new URL("../", import.meta.url));

test("formatThirdPartyLicenses deduplicates identical license texts and preserves notices", () => {
  const output = formatThirdPartyLicenses({
    rust: [
      {
        name: "alpha",
        version: "1.0.0",
        license: "MIT",
        repository: "https://example.com/alpha",
        authors: ["Alice"],
        licenseTexts: [
          {
            file: "LICENSE",
            text: normalizeLicenseText("MIT License\n\nCopyright Alice\r\n"),
          },
        ],
        noticeTexts: [],
      },
      {
        name: "beta",
        version: "2.0.0",
        license: "MPL-2.0",
        repository: "https://example.com/beta",
        authors: ["Bob"],
        licenseTexts: [
          {
            file: "LICENSE",
            text: normalizeLicenseText("Mozilla Public License Version 2.0\n"),
          },
        ],
        noticeTexts: [
          {
            file: "NOTICE",
            text: normalizeLicenseText("Portions from Upstream."),
          },
        ],
      },
    ],
    javascript: [
      {
        name: "gamma",
        version: "3.0.0",
        license: "MIT",
        repository: "https://example.com/gamma",
        authors: [],
        licenseTexts: [
          {
            file: "LICENSE",
            text: normalizeLicenseText("MIT License\n\nCopyright Alice\n"),
          },
        ],
        noticeTexts: [],
      },
    ],
  });

  assert.match(output, /alpha 1\.0\.0 \(MIT\)/);
  assert.match(output, /beta 2\.0\.0 \(MPL-2\.0\)/);
  assert.match(output, /gamma 3\.0\.0 \(MIT\)/);
  assert.match(output, /Portions from Upstream\./);
  // alpha and gamma share the exact same MIT text, so it should appear once in the license texts section.
  const occurrences = output.match(/Copyright Alice/g) ?? [];
  assert.equal(occurrences.length, 1);
  // MPL-2.0 source-code notice is present.
  assert.match(output, /MPL-2\.0/);
});

test("tauri.conf.json bundles LICENSE, NOTICE, and THIRD-PARTY-LICENSES.txt as app resources", async () => {
  const config = JSON.parse(
    await readFile(
      new URL("../apps/desktop/src-tauri/tauri.conf.json", import.meta.url),
      "utf8",
    ),
  );
  const { resources } = config.bundle;
  assert.equal(resources["../../../LICENSE"], "LICENSE");
  assert.equal(resources["../../../NOTICE"], "NOTICE");
  assert.equal(resources["../../../THIRD-PARTY-LICENSES.txt"], "THIRD-PARTY-LICENSES.txt");

  const notices = await readFile(
    new URL("../THIRD-PARTY-LICENSES.txt", import.meta.url),
    "utf8",
  );
  assert.ok(notices.length > 1000, "THIRD-PARTY-LICENSES.txt should be populated");
  assert.match(notices, /tauri /);
  assert.match(notices, /dockview-core /);
  assert.match(notices, /mermaid /);
  assert.ok(
    !notices.includes("elkjs "),
    "THIRD-PARTY-LICENSES.txt should not list excluded elkjs",
  );
  assert.ok(
    !notices.includes("EPL-2.0"),
    "THIRD-PARTY-LICENSES.txt should not include EPL-2.0 from excluded elkjs",
  );
});

test("desktop Vite production bundle excludes elkjs", async () => {
  const outDir = await mkdtemp(join(tmpdir(), "mt-desktop-dist-"));
  try {
    await execFileAsync(
      "pnpm",
      ["--filter", "desktop", "exec", "vite", "build", "--outDir", outDir],
      { cwd: repoRoot },
    );
    const assetsDir = join(outDir, "assets");
    const files = await readdir(assetsDir);
    const elkAssets = files.filter((file) => /^elk-/i.test(file));
    assert.deepEqual(
      elkAssets,
      [],
      `Expected no elk layout chunks in desktop dist, found: ${elkAssets.join(", ")}`,
    );
    for (const file of files) {
      if (!file.endsWith(".js")) continue;
      const content = await readFile(join(assetsDir, file), "utf8");
      assert.ok(
        !content.includes("elk.layered") && !content.includes("org.eclipse.elk"),
        `Found Eclipse ELK / elkjs code in desktop bundle asset ${file}`,
      );
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

// Vite builds one bundle per project at a time, and test files run in
// parallel, so the bundle tests share this file and run in turn.

// Only the in-memory browser mock (apps/desktop/src/api/mock.ts) says this.
const MOCK_MARKER = "Browser preview does not validate typed results";

async function buildDesktop(args) {
  const outDir = await mkdtemp(join(tmpdir(), "mt-desktop-dist-"));
  await execFileAsync(
    "pnpm",
    ["--filter", "desktop", "exec", "vite", "build", "--outDir", outDir, ...args],
    { cwd: repoRoot },
  );
  const assets = join(outDir, "assets");
  const scripts = (await readdir(assets)).filter((file) => file.endsWith(".js"));
  const contents = await Promise.all(scripts.map((file) => readFile(join(assets, file), "utf8")));
  const html = await readFile(join(outDir, "index.html"), "utf8");
  return { outDir, bundle: contents.join("\n"), html };
}

test("the desktop app's production bundle never ships the browser mock", async () => {
  const { outDir, bundle } = await buildDesktop([]);
  try {
    assert.ok(!bundle.includes(MOCK_MARKER), "Found the browser mock in the desktop bundle");
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

test("the website's app demo is the desktop app on the browser mock, served from /demo/", async () => {
  const { outDir, bundle, html } = await buildDesktop(["--mode", "demo", "--base", "/demo/"]);
  try {
    assert.ok(bundle.includes(MOCK_MARKER), "The demo build should run on the browser mock");
    assert.match(html, /src="\/demo\/assets\//, "The demo should load its assets from /demo/");
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
