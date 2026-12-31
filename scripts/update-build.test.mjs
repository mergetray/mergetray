import { test } from "node:test";
import assert from "node:assert/strict";
import {
  fetchReleaseDates,
  fetchReleaseNotes,
  findUpdateBuild,
} from "./update-build.mjs";

test("select the latest successful promoted release and parse its promoted version and commit from the artifact name", async (t) => {
  const promotedCommit = "a".repeat(40);
  const mainHeadAtPromote = "f".repeat(40);
  const promoteRun = {
    id: 456,
    head_sha: mainHeadAtPromote,
    run_number: 3,
    updated_at: "2026-12-31T12:00:00Z",
  };
  let promoteRuns = [promoteRun];
  let legacyRuns = [];
  let artifacts = [
    { name: `MergeTray-update-0.3.16-${promotedCommit}`, expired: false },
  ];
  const requests = [];
  t.mock.method(globalThis, "fetch", async (url) => {
    requests.push(url);
    if (url.includes("/artifacts")) return Response.json({ artifacts });
    if (url.includes("promote-release.yml/runs"))
      return Response.json({ workflow_runs: promoteRuns });
    if (url.includes("build-macos.yml/runs"))
      return Response.json({ workflow_runs: legacyRuns });
    throw new Error(`Unexpected URL: ${url}`);
  });

  // Preview mode returns metadata (with the promoted preview commit, not the promote run's head_sha) without downloading.
  const preview = await findUpdateBuild("owner/repo", "fixture", false);
  assert.equal(preview.run.id, 456);
  assert.equal(preview.artifactName, null);
  assert.equal(preview.version, "0.3.16");
  assert.equal(preview.commit, promotedCommit);
  const query = new URL(requests[0]).searchParams;
  assert.equal(query.get("branch"), "main");
  assert.equal(query.get("event"), "workflow_dispatch");
  assert.equal(query.get("status"), "success");

  // Publish mode requires an unexpired promoted artifact.
  const release = await findUpdateBuild("owner/repo", "fixture", true);
  assert.equal(
    release.artifactName,
    `MergeTray-update-0.3.16-${promotedCommit}`,
  );
  assert.equal(release.version, "0.3.16");
  assert.equal(release.commit, promotedCommit);

  // Expired artifact fails publish, while metadata-only preview still resolves commit/version.
  artifacts[0].expired = true;
  const expiredPreview = await findUpdateBuild("owner/repo", "fixture", false);
  assert.equal(expiredPreview.commit, promotedCommit);
  assert.equal(expiredPreview.artifactName, null);
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true),
    /signed update package/,
  );

  // Missing or malformed artifact name fails publish.
  artifacts = [{ name: "MergeTray-update-invalid", expired: false }];
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true),
    /signed update package/,
  );

  // Transition fallback: before any promote-release.yml run succeeds, falls back to latest legacy build-macos.yml run.
  promoteRuns = [];
  const legacyRun = { id: 123, head_sha: "b".repeat(40), run_number: 13 };
  legacyRuns = [legacyRun];
  artifacts = [{ name: `MergeTray-update-${legacyRun.head_sha}`, expired: false }];
  const fallback = await findUpdateBuild("owner/repo", "fixture", true);
  assert.equal(fallback.run.id, 123);
  assert.equal(fallback.version, "0.3.13");
  assert.equal(fallback.commit, legacyRun.head_sha);
  assert.equal(fallback.artifactName, `MergeTray-update-${legacyRun.head_sha}`);

  // Fresh repo with neither promote nor legacy runs: allowed unless a build is required.
  legacyRuns = [];
  assert.equal(await findUpdateBuild("owner/repo", "fixture", false), null);
  assert.equal(await findUpdateBuild("owner/repo", "fixture", true), null);
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true, { requireBuild: true }),
    /promoted release|successful main build/i,
  );

  // Fresh repo where GitHub has not indexed either workflow yet (404 on runs endpoint).
  t.mock.method(
    globalThis,
    "fetch",
    async () => new Response("", { status: 404 }),
  );
  assert.equal(await findUpdateBuild("owner/repo", "fixture", false), null);
  assert.equal(await findUpdateBuild("owner/repo", "fixture", true), null);
  await assert.rejects(
    findUpdateBuild("owner/repo", "fixture", true, { requireBuild: true }),
    /promoted release|successful main build/i,
  );

  // 404 on the artifacts endpoint for an existing run is still an error.
  t.mock.method(globalThis, "fetch", async (url) => {
    if (url.includes("/artifacts")) return new Response("", { status: 404 });
    if (url.includes("promote-release.yml/runs"))
      return Response.json({ workflow_runs: [promoteRun] });
    return Response.json({ workflow_runs: [] });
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
