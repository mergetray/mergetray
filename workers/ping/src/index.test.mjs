import assert from "node:assert/strict";
import test from "node:test";

import { handleRequest } from "./index.mjs";

function makeFakeDb() {
  const rows = new Map();
  return {
    rows,
    prepare(sql) {
      assert.match(sql, /INSERT INTO daily_installs/i);
      return {
        bind(day, installId, version) {
          return {
            async run() {
              const key = `${day}:${installId}`;
              const existing = rows.get(key);
              if (existing) {
                existing.version = version;
                existing.launches += 1;
              } else {
                rows.set(key, { day, installId, version, launches: 1 });
              }
              return { success: true };
            },
          };
        },
      };
    },
  };
}

const VALID_ID = "550e8400-e29b-41d4-a716-446655440000";

test("POST /ping records a daily install and upserts repeat pings", async () => {
  const db = makeFakeDb();
  const now = () => new Date("2026-12-20T18:00:00.000Z");

  const first = await handleRequest(
    new Request("https://mergetray-ping.example.workers.dev/ping", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ installId: VALID_ID.toUpperCase(), version: "0.4.2" }),
    }),
    { DB: db },
    now,
  );
  assert.equal(first.status, 204);
  assert.equal(first.headers.get("cache-control"), "no-store");

  const second = await handleRequest(
    new Request("https://mergetray-ping.example.workers.dev/ping", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ installId: VALID_ID, version: "0.4.3-rc.1" }),
    }),
    { DB: db },
    now,
  );
  assert.equal(second.status, 204);

  assert.deepEqual(db.rows.get(`2026-12-20:${VALID_ID}`), {
    day: "2026-12-20",
    installId: VALID_ID,
    version: "0.4.3-rc.1",
    launches: 2,
  });
});

test("rejects wrong methods, unknown paths, invalid payloads, and oversized bodies", async () => {
  const db = makeFakeDb();
  const env = { DB: db };

  const health = await handleRequest(
    new Request("https://mergetray-ping.example.workers.dev/health", { method: "GET" }),
    env,
  );
  assert.equal(health.status, 200);

  const notFound = await handleRequest(
    new Request("https://mergetray-ping.example.workers.dev/other", { method: "POST" }),
    env,
  );
  assert.equal(notFound.status, 404);

  const wrongMethod = await handleRequest(
    new Request("https://mergetray-ping.example.workers.dev/ping", { method: "GET" }),
    env,
  );
  assert.equal(wrongMethod.status, 405);

  for (const body of [
    "not json",
    JSON.stringify({ installId: "not-a-uuid", version: "0.4.2" }),
    JSON.stringify({ installId: VALID_ID, version: "bad version" }),
    JSON.stringify({ installId: VALID_ID, version: "0.4.2", extra: true }),
    JSON.stringify({ installId: VALID_ID, version: "0.4.2" }) + " ".repeat(1024),
  ]) {
    const res = await handleRequest(
      new Request("https://mergetray-ping.example.workers.dev/ping", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body,
      }),
      env,
    );
    assert.ok(res.status === 400 || res.status === 413, `expected 400/413, got ${res.status}`);
  }

  assert.equal(db.rows.size, 0);
});
