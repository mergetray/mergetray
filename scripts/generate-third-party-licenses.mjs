import { execFileSync } from "node:child_process";
import {
  existsSync,
  readdirSync,
  readFileSync,
  realpathSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const repoRoot = fileURLToPath(new URL("../", import.meta.url));
const outputPath = join(repoRoot, "THIRD-PARTY-LICENSES.txt");

// Excluded from apps/desktop runtime bundle:
// - elkjs: excluded by apps/desktop/vite.config.ts (Mermaid falls back to Dagre)
// - @tailwindcss/vite, tailwindcss: build-time CSS compiler plugins only
const EXCLUDED_JS_PACKAGES = new Set([
  "elkjs",
  "@tailwindcss/vite",
  "tailwindcss",
]);

function asciiCompare(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function normalizeLicenseText(text) {
  return text
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .split("\n")
    .map((line) => line.trimEnd())
    .join("\n")
    .trim();
}

function isBoilerplateStandardLicense(text) {
  // Pure standard texts without a specific copyright holder can be deduplicated
  // across minor line-wrapping differences (e.g. Apache-2.0 and MPL-2.0).
  const hasSpecificCopyright =
    /copyright\b/i.test(text) && !/\[yyyy\]\s+\[name of copyright owner\]/i.test(text);
  if (hasSpecificCopyright) return false;
  return (
    /Apache License[\s\S]*Version 2\.0,\s*January 2004/i.test(text) ||
    /Mozilla Public License Version 2\.0/i.test(text)
  );
}

function deduplicationKey(text) {
  if (isBoilerplateStandardLicense(text)) {
    return `std:${text.replace(/\s+/g, " ").trim()}`;
  }
  return `raw:${text}`;
}

function readPackageTextFiles(dir) {
  if (!existsSync(dir)) {
    return { licenseTexts: [], noticeTexts: [] };
  }
  const entries = readdirSync(dir).sort(asciiCompare);
  const licenseTexts = [];
  const noticeTexts = [];
  for (const name of entries) {
    const full = join(dir, name);
    let stat;
    try {
      stat = statSync(full);
    } catch {
      continue;
    }
    if (!stat.isFile()) continue;
    if (/^(licen[cs]e|copying|unlicense)/i.test(name)) {
      const text = normalizeLicenseText(readFileSync(full, "utf8"));
      if (text) licenseTexts.push({ file: name, text });
    } else if (/^(notice|third[_-]party)/i.test(name)) {
      const text = normalizeLicenseText(readFileSync(full, "utf8"));
      if (text) noticeTexts.push({ file: name, text });
    }
  }
  return { licenseTexts, noticeTexts };
}

function normalizeRepositoryUrl(repo, homepage, fallback) {
  let raw = "";
  if (typeof repo === "string") {
    raw = repo;
  } else if (repo && typeof repo === "object" && typeof repo.url === "string") {
    raw = repo.url;
  } else if (typeof homepage === "string") {
    raw = homepage;
  }
  raw = raw.trim();
  if (!raw) return fallback;
  if (raw.startsWith("git+")) raw = raw.slice(4);
  if (raw.startsWith("git://")) raw = `https://${raw.slice(6)}`;
  if (raw.startsWith("github:")) raw = `https://github.com/${raw.slice(7)}`;
  if (raw.endsWith(".git")) raw = raw.slice(0, -4);
  return raw;
}

function inferJsLicense(pkg, licenseTexts) {
  if (typeof pkg.license === "string" && pkg.license.trim()) {
    return pkg.license.trim();
  }
  if (pkg.license && typeof pkg.license === "object" && typeof pkg.license.type === "string") {
    return pkg.license.type.trim();
  }
  const first = licenseTexts[0]?.text ?? "";
  if (/MIT License/i.test(first)) return "MIT";
  if (/Apache License[\s\S]*Version 2\.0/i.test(first)) return "Apache-2.0";
  if (/ISC License/i.test(first)) return "ISC";
  return "See license text";
}

function extractAuthors(pkg) {
  if (Array.isArray(pkg.authors)) {
    return pkg.authors.filter((a) => typeof a === "string" && a.trim());
  }
  if (typeof pkg.author === "string" && pkg.author.trim()) {
    return [pkg.author.trim()];
  }
  if (pkg.author && typeof pkg.author === "object" && typeof pkg.author.name === "string") {
    return [pkg.author.name.trim()];
  }
  return [];
}

function collectRustPackagesForTarget(target) {
  const stdout = execFileSync(
    "cargo",
    [
      "metadata",
      "--format-version",
      "1",
      "--locked",
      "--filter-platform",
      target,
    ],
    {
      cwd: repoRoot,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    },
  );
  const meta = JSON.parse(stdout);
  const byId = new Map(meta.packages.map((pkg) => [pkg.id, pkg]));
  const nodes = new Map(meta.resolve.nodes.map((node) => [node.id, node]));
  const root = meta.packages.find((pkg) => pkg.name === "mergetray-desktop");
  if (!root) {
    throw new Error("Could not find mergetray-desktop in cargo metadata.");
  }
  const workspaceIds = new Set(meta.workspace_members);
  const visited = new Set();
  const queue = [root.id];
  while (queue.length > 0) {
    const id = queue.shift();
    if (visited.has(id)) continue;
    visited.add(id);
    const node = nodes.get(id);
    if (!node) continue;
    for (const dep of node.deps) {
      // Only include normal (runtime) dependencies; skip dev and build dependencies.
      const isNormal = dep.dep_kinds.some((kind) => kind.kind === null);
      if (isNormal) queue.push(dep.pkg);
    }
  }

  const results = new Map();
  for (const id of visited) {
    if (workspaceIds.has(id)) continue;
    const pkg = byId.get(id);
    if (!pkg) continue;
    const key = `${pkg.name}@${pkg.version}`;
    if (results.has(key)) continue;
    const dir = dirname(pkg.manifest_path);
    const { licenseTexts, noticeTexts } = readPackageTextFiles(dir);
    results.set(key, {
      name: pkg.name,
      version: pkg.version,
      license: pkg.license || pkg.license_file || "See license text",
      repository: normalizeRepositoryUrl(
        pkg.repository,
        pkg.homepage,
        `https://crates.io/crates/${pkg.name}`,
      ),
      authors: extractAuthors(pkg),
      licenseTexts,
      noticeTexts,
    });
  }
  return results;
}

export function collectRustPackages() {
  const combined = new Map();
  for (const target of ["aarch64-apple-darwin", "x86_64-apple-darwin"]) {
    for (const [key, entry] of collectRustPackagesForTarget(target)) {
      if (!combined.has(key)) combined.set(key, entry);
    }
  }
  return [...combined.values()].sort(
    (a, b) => asciiCompare(a.name, b.name) || asciiCompare(a.version, b.version),
  );
}

export function collectJavascriptPackages() {
  const desktopRoot = join(repoRoot, "apps", "desktop");
  const rootPkg = JSON.parse(
    readFileSync(join(desktopRoot, "package.json"), "utf8"),
  );
  const seen = new Map();

  function resolveDepDir(fromDir, depName) {
    let current = fromDir;
    while (true) {
      const candidate = join(current, "node_modules", depName);
      if (existsSync(candidate)) return candidate;
      const parent = dirname(current);
      if (parent === current) return null;
      current = parent;
    }
  }

  function visit(pkgDir) {
    const realDir = realpathSync(pkgDir);
    const pkgJsonPath = join(realDir, "package.json");
    if (!existsSync(pkgJsonPath)) return;
    const pkg = JSON.parse(readFileSync(pkgJsonPath, "utf8"));
    if (
      !pkg.name ||
      EXCLUDED_JS_PACKAGES.has(pkg.name) ||
      pkg.name.startsWith("@types/")
    ) {
      return;
    }
    const key = `${pkg.name}@${pkg.version}`;
    if (seen.has(key)) return;

    const { licenseTexts, noticeTexts } = readPackageTextFiles(realDir);
    seen.set(key, {
      name: pkg.name,
      version: pkg.version,
      license: inferJsLicense(pkg, licenseTexts),
      repository: normalizeRepositoryUrl(
        pkg.repository,
        pkg.homepage,
        `https://www.npmjs.com/package/${pkg.name}`,
      ),
      authors: extractAuthors(pkg),
      licenseTexts,
      noticeTexts,
    });

    const deps = {
      ...(pkg.dependencies ?? {}),
      ...(pkg.optionalDependencies ?? {}),
    };
    for (const depName of Object.keys(deps).sort(asciiCompare)) {
      if (EXCLUDED_JS_PACKAGES.has(depName) || depName.startsWith("@types/")) {
        continue;
      }
      const depDir = resolveDepDir(realDir, depName);
      if (depDir) visit(depDir);
    }
  }

  for (const depName of Object.keys(rootPkg.dependencies ?? {}).sort(
    asciiCompare,
  )) {
    if (EXCLUDED_JS_PACKAGES.has(depName) || depName.startsWith("@types/")) {
      continue;
    }
    const depDir = resolveDepDir(desktopRoot, depName);
    if (depDir) visit(depDir);
  }

  return [...seen.values()].sort(
    (a, b) => asciiCompare(a.name, b.name) || asciiCompare(a.version, b.version),
  );
}

export function formatThirdPartyLicenses({ rust, javascript }) {
  const licenseMap = new Map();
  const licenseList = [];

  function registerLicense(text, ownerLabel) {
    const key = deduplicationKey(text);
    let entry = licenseMap.get(key);
    if (!entry) {
      entry = {
        id: `L${licenseList.length + 1}`,
        text,
        owners: [],
      };
      licenseMap.set(key, entry);
      licenseList.push(entry);
    }
    if (!entry.owners.includes(ownerLabel)) {
      entry.owners.push(ownerLabel);
    }
    return entry.id;
  }

  const notices = [];

  function formatSection(title, items) {
    const lines = [
      "========================================================================",
      `${title} (${items.length})`,
      "========================================================================",
      "",
    ];
    for (const item of items) {
      const label = `${item.name} ${item.version}`;
      const refs = [];
      for (const lic of item.licenseTexts) {
        const ref = registerLicense(lic.text, label);
        if (!refs.includes(ref)) refs.push(ref);
      }
      for (const notice of item.noticeTexts) {
        notices.push({
          owner: `${label} (${notice.file})`,
          text: notice.text,
        });
      }
      lines.push(`- ${label} (${item.license})`);
      if (item.repository) {
        lines.push(`  Source: ${item.repository}`);
      }
      if (item.authors.length > 0 && refs.length === 0) {
        lines.push(`  Authors: ${item.authors.join(", ")}`);
      }
      if (refs.length > 0) {
        lines.push(`  License text: ${refs.map((id) => `[${id}]`).join(", ")}`);
      }
    }
    lines.push("");
    return lines.join("\n");
  }

  const allItems = [...rust, ...javascript];
  const mplItems = allItems.filter((item) => /\bMPL-2\.0\b/.test(item.license));

  const headerLines = [
    "MergeTray Third-Party Software Licenses and Notices",
    "========================================================================",
    "",
    "MergeTray bundles the third-party open-source components listed below",
    "(compiled Rust crates and bundled JavaScript/CSS packages). This file is",
    "generated from Cargo.lock and pnpm-lock.yaml by",
    "`scripts/generate-third-party-licenses.mjs`.",
    "",
    "See LICENSE for MergeTray's Apache License 2.0 terms and NOTICE for",
    "additional project attributions and trademark notices.",
  ];

  if (mplItems.length > 0) {
    headerLines.push(
      "",
      "Mozilla Public License 2.0 (MPL-2.0) Source Availability:",
      "Unmodified upstream source code for MPL-2.0 components listed below is",
      "publicly available at each component's listed Source URL (and via",
      "https://crates.io or https://www.npmjs.com).",
    );
  }
  headerLines.push("");

  const rustSection = formatSection("Rust Dependencies", rust);
  const jsSection = formatSection("JavaScript Dependencies", javascript);

  const noticeLines = [];
  if (notices.length > 0) {
    noticeLines.push(
      "========================================================================",
      `Third-Party Notice Files (${notices.length})`,
      "========================================================================",
      "",
    );
    for (const notice of notices) {
      noticeLines.push(
        `--- ${notice.owner} ---`,
        "",
        notice.text,
        "",
      );
    }
  }

  const licenseLines = [
    "========================================================================",
    `License Texts (${licenseList.length})`,
    "========================================================================",
    "",
  ];
  for (const entry of licenseList) {
    licenseLines.push(
      `--- [${entry.id}] Used by: ${entry.owners.join(", ")} ---`,
      "",
      entry.text,
      "",
    );
  }

  return `${[
    headerLines.join("\n"),
    rustSection,
    jsSection,
    noticeLines.join("\n"),
    licenseLines.join("\n"),
  ]
    .filter(Boolean)
    .join("\n")
    .trimEnd()}\n`;
}

export function generateThirdPartyLicenses() {
  const rust = collectRustPackages();
  const javascript = collectJavascriptPackages();
  return formatThirdPartyLicenses({ rust, javascript });
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  const checkMode = process.argv.includes("--check");
  const generated = generateThirdPartyLicenses();
  if (checkMode) {
    const existing = existsSync(outputPath)
      ? readFileSync(outputPath, "utf8")
      : "";
    if (existing !== generated) {
      console.error(
        "THIRD-PARTY-LICENSES.txt is out of date. Run `pnpm licenses:generate` to regenerate it.",
      );
      process.exit(1);
    }
  } else {
    writeFileSync(outputPath, generated, "utf8");
  }
}
