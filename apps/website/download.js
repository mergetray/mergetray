// The site's Download buttons (any link with data-download) open a dialog that
// says what you're getting, from the published release, and downloads it.
// Self-contained: the home page bundles it, and the updates page and the docs
// load it as is. Without JavaScript the link still goes to /updates/.

// The site this script came from (the docs load it from the site's own
// server in development). Built from the origin on purpose: Vite rewrites
// `new URL("...", import.meta.url)` into a bundled asset path.
const site = new URL(import.meta.url).origin;
const manifestUrl = `${site}/updates/latest.json`;
const updatesUrl = `${site}/updates/`;
const iconUrl = `${site}/icon.png`;

const STYLE = `
.mt-download {
  --dl-surface: #171513;
  --dl-raised: #1e1b18;
  --dl-line: #2c2927;
  --dl-text: #f1ede6;
  --dl-body: #b8b1a8;
  --dl-muted: #9a938a;
  --dl-accent: #f26c47;
  /* Centered whatever the host page resets (the docs reset dialog margins). */
  position: fixed;
  inset: 0;
  margin: auto;
  height: fit-content;
  max-height: calc(100vh - 32px);
  overflow: auto;
  width: min(440px, calc(100vw - 32px));
  padding: 0;
  border: 1px solid var(--dl-line);
  border-radius: 14px;
  background: var(--dl-surface);
  color: var(--dl-text);
  font-family: "DM Sans", ui-sans-serif, system-ui, sans-serif;
  box-shadow: 0 2px 6px rgb(0 0 0 / 0.25), 0 32px 80px -16px rgb(0 0 0 / 0.6);
}
@media (prefers-color-scheme: light) {
  .mt-download {
    --dl-surface: #ffffff;
    --dl-raised: #f6f3ee;
    --dl-line: #e4ded5;
    --dl-text: #1d1a17;
    --dl-body: #57504a;
    --dl-muted: #6b645c;
    --dl-accent: #c03d19;
    box-shadow: 0 2px 6px rgb(0 0 0 / 0.06), 0 32px 80px -16px rgb(0 0 0 / 0.25);
  }
}
.mt-download::backdrop {
  background: rgb(10 9 8 / 0.35);
  backdrop-filter: blur(10px) saturate(0.9);
  -webkit-backdrop-filter: blur(10px) saturate(0.9);
}
.mt-download[open] {
  animation: mt-download-in 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mt-download[open]::backdrop {
  animation: mt-download-fade 220ms ease;
}
@keyframes mt-download-in {
  from { opacity: 0; transform: translateY(8px) scale(0.98); }
}
@keyframes mt-download-fade {
  from { opacity: 0; }
}
@media (prefers-reduced-motion: reduce) {
  .mt-download[open],
  .mt-download[open]::backdrop { animation: none; }
}
.mt-download-body { padding: 24px 24px 20px; }
.mt-download-head { display: flex; align-items: center; gap: 14px; margin-bottom: 20px; }
.mt-download-head img { width: 44px; height: 44px; border-radius: 11px; flex-shrink: 0; }
.mt-download h2 {
  margin: 0;
  font-family: Manrope, "DM Sans", ui-sans-serif, system-ui, sans-serif;
  font-size: 19px;
  font-weight: 700;
  letter-spacing: -0.02em;
  line-height: 1.2;
}
.mt-download-sub { margin: 3px 0 0; font-size: 13px; color: var(--dl-muted); }
.mt-download dl {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: 9px 18px;
  margin: 0 0 20px;
  padding: 14px 16px;
  border-radius: 10px;
  background: var(--dl-raised);
  font-size: 13.5px;
  line-height: 1.4;
}
.mt-download dt { color: var(--dl-muted); }
.mt-download dd { margin: 0; color: var(--dl-text); }
.mt-download code {
  font-family: ui-monospace, "SF Mono", Menlo, monospace;
  font-size: 12.5px;
}
.mt-download h3 { margin: 0 0 8px; font-size: 13.5px; font-weight: 600; }
.mt-download ol {
  margin: 0;
  padding-left: 20px;
  font-size: 13.5px;
  line-height: 1.6;
  color: var(--dl-body);
}
.mt-download ol strong { color: var(--dl-text); font-weight: 500; }
.mt-download-error { margin: 0 0 4px; font-size: 14px; line-height: 1.55; color: var(--dl-body); }
.mt-download-foot {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 14px 24px;
  border-top: 1px solid var(--dl-line);
}
.mt-download-foot a.mt-download-notes {
  margin-right: auto;
  font-size: 13px;
  color: var(--dl-muted);
  text-decoration: underline;
  text-underline-offset: 3px;
}
.mt-download-foot a.mt-download-notes:hover { color: var(--dl-text); }
.mt-download-button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: 32px;
  padding: 5px 12px;
  border-radius: 8px;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", "Helvetica Neue", sans-serif;
  font-size: 13px;
  font-weight: 500;
  text-decoration: none;
  cursor: pointer;
  transition: background-color 150ms ease, opacity 150ms ease;
}
.mt-download-cancel {
  border: 1px solid var(--dl-line);
  background: transparent;
  color: var(--dl-text);
}
.mt-download-cancel:hover { background: var(--dl-raised); }
/* The app's "New stream" button: the brand orange as a 1px border around a
   fill darkened 18%, so white text passes WCAG AA. */
.mt-download-go {
  gap: 6px;
  padding-left: 9px;
  border: 1px solid var(--dl-accent);
  background: color-mix(in srgb, var(--dl-accent) 82%, #000);
  color: #fff;
}
.mt-download-go:hover { background: color-mix(in srgb, var(--dl-accent) 72%, #000); color: #fff; }
.mt-download-go[aria-disabled="true"] { opacity: 0.5; pointer-events: none; }
.mt-download-button:focus-visible,
.mt-download-notes:focus-visible {
  outline: 2px solid #3b82f6;
  outline-offset: 2px;
}
`;

const megabytes = (bytes) => `${(bytes / 1_000_000).toFixed(1)} MB`;
const day = (iso) => {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleDateString("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });
};

let dialog = null;

function build() {
  const style = document.createElement("style");
  style.textContent = STYLE;
  document.head.append(style);

  dialog = document.createElement("dialog");
  dialog.className = "mt-download";
  dialog.setAttribute("aria-labelledby", "mt-download-title");
  dialog.innerHTML = `
    <div class="mt-download-body">
      <div class="mt-download-head">
        <img src="${iconUrl}" alt="" width="44" height="44" />
        <div>
          <h2 id="mt-download-title">Download MergeTray</h2>
          <p class="mt-download-sub" data-slot="sub">Looking for the latest build…</p>
        </div>
      </div>
      <div data-slot="details"></div>
    </div>
    <div class="mt-download-foot">
      <a class="mt-download-notes" href="${updatesUrl}">Release notes</a>
      <button type="button" class="mt-download-button mt-download-cancel" data-slot="cancel">Cancel</button>
      <a class="mt-download-button mt-download-go" data-slot="go" aria-disabled="true"><svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.5v8M4.5 7l3.5 3.5L11.5 7M3 13.5h10" /></svg>Download</a>
    </div>`;
  document.body.append(dialog);

  dialog.querySelector('[data-slot="cancel"]').addEventListener("click", () => dialog.close());
  // A click on the blurred page around it closes it.
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close();
  });
  dialog.querySelector('[data-slot="go"]').addEventListener("click", () => {
    const sub = dialog.querySelector('[data-slot="sub"]');
    sub.textContent = "Your download has started. Then:";
  });
}

function show(content) {
  const sub = dialog.querySelector('[data-slot="sub"]');
  const details = dialog.querySelector('[data-slot="details"]');
  const go = dialog.querySelector('[data-slot="go"]');
  if (content.error) {
    sub.textContent = "The latest build is unavailable.";
    details.innerHTML = `<p class="mt-download-error"></p>`;
    const reason = /[.!?]$/.test(content.error) ? content.error : `${content.error}.`;
    details.firstElementChild.textContent = `${reason} Try again from the updates page.`;
    go.setAttribute("aria-disabled", "true");
    go.removeAttribute("href");
    return;
  }
  const { version, date, url, size } = content;
  sub.textContent = `Version ${version}${date ? ` · ${date}` : ""}`;
  const file = url.split("/").pop();
  details.innerHTML = `
    <dl>
      <dt>File</dt><dd><code></code><span data-slot="size"></span></dd>
      <dt>Needs</dt><dd>An Apple Silicon Mac with macOS 14 or later</dd>
    </dl>
    <h3>To install</h3>
    <ol>
      <li>Double-click the archive to extract <strong>MergeTray.app</strong>.</li>
      <li>Drag it into your <strong>Applications</strong> folder.</li>
      <li>Open MergeTray. It walks you through setup and updates itself after that.</li>
      <li>If macOS blocks the app, don't override it. Report the exact message.</li>
    </ol>`;
  details.querySelector("code").textContent = file;
  if (size) details.querySelector('[data-slot="size"]').textContent = ` · ${megabytes(size)}`;
  go.href = url;
  go.setAttribute("download", file);
  go.removeAttribute("aria-disabled");
}

// Back to "looking", with nothing left over from an earlier failed lookup.
function reset() {
  dialog.querySelector('[data-slot="sub"]').textContent = "Looking for the latest build…";
  dialog.querySelector('[data-slot="details"]').replaceChildren();
  const go = dialog.querySelector('[data-slot="go"]');
  go.setAttribute("aria-disabled", "true");
  go.removeAttribute("href");
  go.removeAttribute("download");
}

// Archive sizes by URL, once asked for (null if the host didn't say).
const sizes = new Map();

let loading = null;

// Every opening looks up the current release, so a reopened dialog never
// offers a build that a newer deploy has retired. One lookup at a time.
function load() {
  loading ??= (async () => {
    const response = await fetch(manifestUrl, { cache: "no-cache" });
    if (!response.ok) throw new Error(`Release lookup failed: HTTP ${response.status}.`);
    const manifest = await response.json();
    const platform = manifest.platforms?.["darwin-aarch64"];
    if (!platform?.url) throw new Error("The release has no Apple Silicon build.");
    return {
      version: manifest.version,
      date: manifest.pub_date ? day(manifest.pub_date) : null,
      url: platform.url,
      size: sizes.get(platform.url) ?? null,
    };
  })().finally(() => {
    loading = null;
  });
  return loading;
}

// The size is a nicety: the file may be on another host that won't say, or
// be slow to. It fills in once known and never holds up the dialog.
function lookUpSize(target) {
  if (sizes.has(target.url)) return;
  sizes.set(target.url, null);
  fetch(target.url, { method: "HEAD", signal: AbortSignal.timeout(5000) })
    .then((head) => {
      const length = Number(head.headers.get("content-length"));
      if (!head.ok || !(length > 0)) return;
      sizes.set(target.url, length);
      // Only if the dialog still shows this build.
      if (dialog?.querySelector('[data-slot="go"]').getAttribute("href") !== target.url) return;
      const slot = dialog.querySelector('[data-slot="size"]');
      if (slot) slot.textContent = ` · ${megabytes(length)}`;
    })
    .catch(() => {
      // Leave it out.
    });
}

async function open() {
  if (!dialog) build();
  reset();
  dialog.showModal();
  try {
    const release = await load();
    show(release);
    lookUpSize(release);
  } catch (error) {
    show({ error: error instanceof Error ? error.message : String(error) });
  }
}

function trackEvent(name, props) {
  if (typeof window.plausible === "function") {
    window.plausible(name, props ? { props } : {});
  }
}

document.addEventListener("click", (event) => {
  const link = event.target instanceof Element ? event.target.closest("a[data-download]") : null;
  if (!link) return;
  const location = link.getAttribute("data-download");
  trackEvent("Download CTA", location ? { location } : undefined);
  // A modified click (new tab, new window) still goes to the updates page.
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0)
    return;
  event.preventDefault();
  void open();
});
