import {
  cp,
  glob,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  fetchReleaseDates,
  fetchReleaseNotes,
  findUpdateBuild,
} from "./update-build.mjs";
import { publishUpdate, undatedVersions } from "./publish-update.mjs";

const ANALYTICS_SNIPPET = `<script type="module">
  if (location.hostname === "mergetray.com") {
    const { init } = await import("/plausible.js");
    init({ domain: "mergetray.com", fileDownloads: true, outboundLinks: true });
  }
</script>`;

const DEMO_FRAME_GUARD = `<script>if (window.self === window.top) location.replace("/");</script>`;

export async function finalizeHtmlPages(output) {
  for await (const path of glob("**/*.html", { cwd: output })) {
    const page = new URL(path, output);
    const html = await readFile(page, "utf8");
    const isDemo = path.replaceAll("\\", "/").startsWith("demo/");
    const updated = isDemo
      ? html
          .replace("<head>", `<head>\n    ${DEMO_FRAME_GUARD}`)
          .replace(
            "</head>",
            `<meta name="robots" content="noindex" />\n</head>`,
          )
      : html.replace("</head>", `${ANALYTICS_SNIPPET}\n</head>`);
    await writeFile(page, updated);
  }
}

export async function writeSitemap(output, origin = "https://mergetray.com") {
  const urls = [];
  for await (const rawPath of glob("**/*.html", { cwd: output })) {
    const normalized = rawPath.replaceAll("\\", "/");
    if (
      normalized === "404.html" ||
      normalized.endsWith("/404.html") ||
      normalized === "demo" ||
      normalized.startsWith("demo/")
    ) {
      continue;
    }
    const route =
      normalized === "index.html"
        ? "/"
        : normalized.endsWith("/index.html")
          ? `/${normalized.slice(0, -"index.html".length)}`
          : `/${normalized}`;
    urls.push(`${origin}${route}`);
  }
  urls.sort();
  const entries = urls
    .map((loc) => `  <url>\n    <loc>${loc}</loc>\n  </url>`)
    .join("\n");
  const xml = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${entries}\n</urlset>\n`;
  await writeFile(new URL("sitemap.xml", output), xml);
}

async function defaultBuildSite(output) {
  await cp(new URL("../apps/website/", import.meta.url), output, {
    recursive: true,
    // Vite bundles these into the homepage. header.js and download.js are
    // also loaded as is by /updates and the docs, so they're copied too.
    filter: (path) => !/\/(homepage|module|typing|how-it-works)\.js$/.test(path),
  });
  execFileSync(
    "pnpm",
    [
      "--filter",
      "desktop",
      "exec",
      "vite",
      "build",
      "--config",
      "vite.website.config.ts",
      "--outDir",
      fileURLToPath(output),
    ],
    { stdio: "inherit" },
  );
  // The homepage embeds the app itself, on the in-memory browser mock, at /demo/.
  execFileSync(
    "pnpm",
    [
      "--filter",
      "desktop",
      "exec",
      "vite",
      "build",
      "--mode",
      "demo",
      "--base",
      "/demo/",
      "--outDir",
      fileURLToPath(new URL("demo/", output)),
    ],
    { stdio: "inherit" },
  );
  // The docs are a Starlight site built for the /docs base path (apps/docs).
  await rm(new URL("docs/", output), { recursive: true, force: true });
  execFileSync("pnpm", ["--filter", "docs", "build"], {
    stdio: "inherit",
    env: { ...process.env, ASTRO_TELEMETRY_DISABLED: "1" },
  });
  await cp(
    new URL("../apps/docs/dist/", import.meta.url),
    new URL("docs/", output),
    { recursive: true },
  );

  // Track every published HTML page, including generated docs. Skip preview hosts
  // and embedded /demo/ iframes.
  await cp(
    new URL(import.meta.resolve("@plausible-analytics/tracker")),
    new URL("plausible.js", output),
  );
  await finalizeHtmlPages(output);
  await writeSitemap(output);
}

export async function buildWebsite({
  env = process.env,
  // Only this directory is uploaded to Pages. Never copy the repository root.
  output = new URL("../dist/website/", import.meta.url),
  buildSite = defaultBuildSite,
} = {}) {
  const token = env.GH_TOKEN?.trim() || "";
  const repository = env.GITHUB_REPOSITORY?.trim() || "";
  const publish = env.PUBLISH_UPDATES === "true";
  const requireBuild = env.REQUIRE_UPDATE_BUILD === "true";

  if (publish && (!token || !repository)) {
    throw new Error(
      "Publishing updates requires both GH_TOKEN and GITHUB_REPOSITORY.",
    );
  }

  await mkdir(output, { recursive: true });
  // Do not retain a manifest or package from an earlier local build.
  await rm(new URL("updates/", output), { recursive: true, force: true });
  await buildSite(output);
  await mkdir(new URL("updates/", output), { recursive: true });

  let latest = null;
  if (token && repository) {
    const selected = await findUpdateBuild(repository, token, publish, {
      requireBuild,
    });
    if (selected) {
      const { run, artifactName } = selected;
      latest = { commit: run.head_sha, builtAt: run.updated_at };
      if (artifactName) {
        const directory = await mkdtemp(join(tmpdir(), "mergetray-update-"));
        try {
          execFileSync(
            "gh",
            [
              "run",
              "download",
              String(run.id),
              "--repo",
              repository,
              "--name",
              artifactName,
              "--dir",
              directory,
            ],
            { stdio: "inherit" },
          );
          const response = await fetch(
            "https://mergetray.com/updates/latest.json",
          );
          if (!response.ok && response.status !== 404) {
            throw new Error(
              `Previous update lookup failed: ${response.status}`,
            );
          }
          const previous = response.ok ? await response.json() : null;
          let notes = null;
          if (previous && previous.version !== `0.3.${run.run_number}`) {
            const base = previous.platforms["darwin-aarch64"].url.match(
              /^https:\/\/mergetray\.com\/updates\/([a-f0-9]{40})\//,
            )?.[1];
            if (!base)
              throw new Error("Previous update has no valid build commit.");
            notes = await fetchReleaseNotes(
              repository,
              token,
              base,
              run.head_sha,
            );
          }
          const releaseDates =
            previous && undatedVersions(previous.notes).length > 0
              ? await fetchReleaseDates(repository, token)
              : null;
          await publishUpdate(
            directory,
            fileURLToPath(new URL("updates/", output)),
            run,
            previous,
            notes,
            releaseDates,
          );
        } finally {
          await rm(directory, { recursive: true, force: true });
        }
      }
    }
  }
  await writeFile(
    new URL("updates/edge.json", output),
    `${JSON.stringify({ schemaVersion: 1, channel: "edge", latest }, null, 2)}\n`,
  );
}

const entry = process.argv[1];
if (entry && import.meta.url === pathToFileURL(resolve(entry)).href) {
  await buildWebsite();
}
