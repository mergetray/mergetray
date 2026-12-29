import { test } from "node:test";
import assert from "node:assert/strict";
import {
  fetchReleaseDates,
  fetchReleaseNotes,
  findUpdateBuild,
} from "./update-build.mjs";

test("select only a successful manual main build and its exact unexpired update artifact; previews never fetch artifacts", async (t) => {
  const run = { id: 123, head_sha: "a".repeat(40), run_number: 42 };
  let runs = [run];
  let artifacts = [
    { name: `MergeTray-update-${run.head_sha}`, expired: false },
  ];
  const requests = [];
  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    return Response.json(
      url.includes("/artifacts") ? { artifacts } : { workflow_runs: runs },
    );
  });
  const preview = await findUpdateBuild("owner/repo", "fixture", false);
  assert.equal(preview.run.id, 123);
  assert.equal(preview.artifactName, null);
  assert.equal(requests.length, 1);
  const query = new URL(requests[0]).searchParams;
  assert.equal(query.get("branch"), "main");
  assert.equal(query.get("event"), "workflow_dispatch");
  assert.equal(query.get("status"), "success");
  const release = await findUpdateBuild("owner/repo", "fixture", true);
  assert.equal(release.artifactName, `MergeTray-update-${run.head_sha}`);
  assert.equal(
    requests.at(-1),
    "https://api.github.com/repos/owner/repo/actions/runs/123/artifacts",
  );
  artifacts[0].expired = true;
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true),
    /signed update package/,
  );
  artifacts = [{ name: "MergeTray-update-another-commit", expired: false }];
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true),
    /signed update package/,
  );

  // Fresh repo with no build-macos.yml runs yet: allowed unless a build is required.
  runs = [];
  assert.equal(await findUpdateBuild("owner/repo", "fixture", false), null);
  assert.equal(await findUpdateBuild("owner/repo", "fixture", true), null);
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true, { requireBuild: true }),
    /successful main build/,
  );

  // Fresh repo where GitHub has not indexed build-macos.yml yet (404 on runs endpoint).
  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 404 }),
  );
  assert.equal(await findUpdateBuild("owner/repo", "fixture", false), null);
  assert.equal(await findUpdateBuild("owner/repo", "fixture", true), null);
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true, { requireBuild: true }),
    /successful main build/,
  );

  // 404 on the artifacts endpoint for an existing run is still an error.
  t.mock.method(globalThis, "fetch", async (url) => {
    if (url.includes("/artifacts")) return new Response("", { status: 404 });
    return Response.json({ workflow_runs: [run] });
  });
  await assert.rejects(findUpdateBuild("owner/repo", "fixture", true), /404/);

  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 403 }),
  );
  await assert.rejects(findUpdateBuild("owner/repo", "fixture", true), /403/);
});

test("collect release notes from GitHub compare API, paginating and falling back on 404 base commits", async (t) => {
  const base = "1".repeat(40);
  const head = "2".repeat(40);
  const requests = [];

  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    if (url.includes("page=2")) {
      return Response.json({
        commits: [
          { parents: [{ sha: "x" }], commit: { message: "Second page fix" } },
        ],
      });
    }
    return new Response(
      JSON.stringify({
        commits: [
          {
            parents: [{ sha: "a" }],
            commit: { message: "First change\n\nDetailed body" },
          },
          {
            parents: [{ sha: "a" }, { sha: "b" }],
            commit: { message: "Merge pull request #1" },
          },
        ],
      }),
      {
        status: 200,
        headers: {
          "content-type": "application/json",
          link: `<https://api.github.com/repos/owner/repo/compare/${base}...${head}?per_page=100&page=2>; rel="next", <https://api.github.com/repos/owner/repo/compare/${base}...${head}?per_page=100&page=2>; rel="last"`,
        },
      },
    );
  });

  const notes = await fetchReleaseNotes("owner/repo", "fixture", base, head);
  assert.equal(notes, "- First change\n- Second page fix");
  assert.equal(requests.length, 2);

  // Empty compare (no single-parent commits) reports a rebuild without code changes.
  t.mock.method(globalThis, "fetch", async () =>
    Response.json({
      commits: [
        {
          parents: [{ sha: "a" }, { sha: "b" }],
          commit: { message: "Merge commit only" },
        },
      ],
    }),
  );
  assert.equal(
    await fetchReleaseNotes("owner/repo", "fixture", base, head),
    "- Rebuilt without code changes.",
  );

  // 404 when the live base commit SHA belongs to the old private repo returns null so fallback notes are used.
  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 404 }),
  );
  assert.equal(
    await fetchReleaseNotes("owner/repo", "fixture", base, head),
    null,
  );

  // Non-404 errors are surfaced.
  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 403 }),
  );
  await assert.rejects(
    fetchReleaseNotes("owner/repo", "fixture", base, head),
    /403/,
  );

  // Never follow a pagination Link to a different origin with the bearer token.
  t.mock.method(globalThis, "fetch", async () => {
    return new Response(JSON.stringify({ commits: [] }), {
      status: 200,
      headers: {
        "content-type": "application/json",
        link: '<https://evil.example/next>; rel="next"',
      },
    });
  });
  await assert.rejects(
    fetchReleaseNotes("owner/repo", "fixture", base, head),
    /Unexpected pagination URL/,
  );
});

test("collect release publication dates from GitHub Releases, skipping drafts and prereleases", async (t) => {
  const requests = [];
  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    if (url.includes("page=2")) {
      return Response.json([
        {
          tag_name: "v0.3.1",
          draft: false,
          prerelease: false,
          published_at: "2026-12-14T02:30:57Z",
        },
      ]);
    }
    return new Response(
      JSON.stringify([
        {
          tag_name: "v0.3.13",
          draft: false,
          prerelease: false,
          published_at: "2026-12-29T01:15:27Z",
        },
        {
          tag_name: "preview",
          draft: false,
          prerelease: true,
          published_at: "2026-12-22T18:51:10Z",
        },
        {
          tag_name: "untagged-draft",
          draft: true,
          prerelease: false,
          published_at: null,
        },
      ]),
      {
        status: 200,
        headers: {
          "content-type": "application/json",
          link: '<https://api.github.com/repos/owner/repo/releases?per_page=100&page=2>; rel="next"',
        },
      },
    );
  });

  const dates = await fetchReleaseDates("owner/repo", "fixture");
  assert.deepEqual(
    [...dates.entries()],
    [
      ["0.3.13", "2026-12-29T01:15:27Z"],
      ["0.3.1", "2026-12-14T02:30:57Z"],
    ],
  );
  assert.equal(requests.length, 2);

  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 404 }),
  );
  assert.equal((await fetchReleaseDates("owner/repo", "fixture")).size, 0);

  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 403 }),
  );
  await assert.rejects(fetchReleaseDates("owner/repo", "fixture"), /403/);

  t.mock.method(globalThis, "fetch", async () => {
    return new Response(JSON.stringify([]), {
      status: 200,
      headers: {
        "content-type": "application/json",
        link: '<https://evil.example/next>; rel="next"',
      },
    });
  });
  await assert.rejects(
    fetchReleaseDates("owner/repo", "fixture"),
    /Unexpected pagination URL/,
  );
});
