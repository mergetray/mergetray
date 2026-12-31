# Website and build feed

The public website lives in `apps/website` in the app repository. It is static
HTML, CSS, SVG, and lightweight ES modules (`homepage.js`, `how-it-works.js`,
`module.js`, `typing.js`, `header.js`, `download.js`, and `updates/release.js`).
`header.js` gives the sticky site header its edge once the page scrolls, and
`download.js` turns every `a[data-download]` link into the download dialog; the
updates page and the docs load both as is. `scripts/build-website.mjs` builds
the site with Vite through `apps/desktop/vite.website.config.ts` (bundling
`homepage.js` with the Three.js exploded-module scene from
`apps/desktop/src/lib/explodedModule`), copies `@plausible-analytics/tracker`
for privacy-friendly analytics, and builds the docs into `dist/website/docs`.

## Development

The website and the docs are separate dev servers that link to each other, so
run both:

```sh
pnpm dev:website   # http://127.0.0.1:8080, with hot reload
pnpm dev:docs      # http://127.0.0.1:4321/docs/, with hot reload
```

The website server redirects `/docs` to the docs server and proxies
`/updates/latest.json` from mergetray.com, so the download dialog shows the live
release. In development the docs' Home, Updates and Download links, and the
`download.js` script they load, come from the website server; without it the
Download button falls back to a dead link.

## Docs

The docs at `mergetray.com/docs` live in `apps/docs`. They are an
[Astro Starlight](https://starlight.astro.build) site: Markdown pages in
`apps/docs/src/content/docs`, the sidebar in `apps/docs/astro.config.mjs`, and
the MergeTray look in `apps/docs/src/styles/theme.css`. Starlight builds for the
`/docs` base path, and `scripts/build-website.mjs` copies the result into
`dist/website/docs`. The build also writes a search index (Pagefind) and
`llms.txt`, `llms-full.txt` and `llms-small.txt` for agents.

Write links between docs pages with the base, as in `/docs/installation/`.
Links to the rest of the site, like `/updates/`, resolve in the full preview
below (or against the website dev server, for the header links). Most sidebar sections in `apps/docs/astro.config.mjs`
autogenerate from their content directories; only the top-level **Get started**
section lists pages manually.

## Preview

```sh
pnpm build:website
python3 -m http.server 4173 --directory dist/website
```

Open http://localhost:4173. The build copies only the public website, the built
docs and the app icon to `dist/website`. It needs `pnpm install` for the docs.
Local builds emit `latest: null` in the build feed.

## GitHub Pages

`Publish website` builds on website and docs pull requests without deploying. On
`mergetray/mergetray`, manual runs, successful manual `Promote preview to production`
completions on `main`, or a merge to `main` that changes website, docs, or
website build/publish files publish the current site and latest promoted build
metadata. Pages deployment and update publication are guarded to
`mergetray/mergetray` so forks can run build checks without failing Pages
deployment or colliding on `CNAME`. Before a repository has any promoted release
on `main` (or legacy `Build macOS app` run), website/docs merges and manual
website deploys still succeed with `latest: null` in `edge.json`. Once a release
exists, a website or docs merge republishes that live app update, as a manual
run does, and fails without changing the site if that release's artifact has
expired. Failed promotions leave the feed unchanged. The website does not
rebuild the app.

One-time repository setup:

1. In Settings → Pages, choose **GitHub Actions** as the source.
2. Set the custom domain to `mergetray.com`. The source includes a matching
   `CNAME`, but Actions deployments also need the Pages setting configured.
3. Set the domain's apex DNS A records to GitHub Pages' addresses:
   `185.199.108.153`, `185.199.109.153`, `185.199.110.153`, `185.199.111.153`.
   Remove conflicting parking records. Preserve mail and verification records.
4. Enable **Enforce HTTPS** once GitHub provisions the certificate.
5. Run `Publish website` after merging, and verify `/`, `/docs/`, `/updates/`,
   and `/updates/edge.json` on the custom domain.

See GitHub's [custom domain documentation](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site).
Domain ownership verification in GitHub is recommended before pointing DNS.

## Update contract

`https://mergetray.com/updates/edge.json` is a public informational feed:

```json
{
  "schemaVersion": 1,
  "channel": "edge",
  "latest": {
    "commit": "full successful app build commit SHA",
    "builtAt": "ISO 8601 workflow completion time"
  }
}
```

`latest` is `null` in local previews when no GitHub Actions run metadata is
available. GitHub Actions reads the build workflow API using its ephemeral token
and never publishes tokens or signing keys.

For actual in-app updates, MergeTray consumes the signed Tauri updater manifest
at `https://mergetray.com/updates/latest.json` (generated by
`scripts/build-website.mjs` and `scripts/publish-update.mjs`), which points to
the signed and notarized package at
`https://mergetray.com/updates/<full commit>/MergeTray.app.tar.gz`. The
`/updates/` page loads `/updates/latest.json` via `apps/website/updates/release.js`
to show the download link and release notes. `apps/website/updates/notes.txt`
supplies the initial fallback notes; subsequent published builds prepend commit
subjects from the GitHub compare API since the previously published commit. See
[production updates](APP-UPDATES.md) and
[the local updater test harness](LOCAL-UPDATER.md).
