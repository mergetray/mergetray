const MAX_BODY_BYTES = 512;
const UUID_V4_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const VERSION_RE = /^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$/;
const MAX_VERSION_LEN = 64;

const UPSERT_SQL = `
INSERT INTO daily_installs (day, install_id, version, launches)
VALUES (?1, ?2, ?3, 1)
ON CONFLICT(day, install_id) DO UPDATE SET
  version = excluded.version,
  launches = launches + 1
`;

const NO_STORE_HEADERS = { "cache-control": "no-store" };

function jsonError(status, message) {
  return new Response(JSON.stringify({ error: message }), {
    status,
    headers: {
      ...NO_STORE_HEADERS,
      "content-type": "application/json",
    },
  });
}

function validatePayload(parsed) {
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return null;
  }
  const keys = Object.keys(parsed);
  if (keys.length !== 2) {
    return null;
  }
  const { installId, version } = parsed;
  if (typeof installId !== "string" || !UUID_V4_RE.test(installId)) {
    return null;
  }
  if (
    typeof version !== "string" ||
    version.length > MAX_VERSION_LEN ||
    !VERSION_RE.test(version)
  ) {
    return null;
  }
  return {
    installId: installId.toLowerCase(),
    version,
  };
}

export async function handleRequest(request, env, now = () => new Date()) {
  const url = new URL(request.url);

  if (url.pathname === "/health") {
    if (request.method !== "GET") {
      return new Response(null, { status: 405, headers: NO_STORE_HEADERS });
    }
    return new Response("ok\n", {
      status: 200,
      headers: { ...NO_STORE_HEADERS, "content-type": "text/plain" },
    });
  }

  if (url.pathname !== "/ping") {
    return new Response(null, { status: 404, headers: NO_STORE_HEADERS });
  }

  if (request.method !== "POST") {
    return new Response(null, { status: 405, headers: NO_STORE_HEADERS });
  }

  const rawBody = await request.text();
  if (new TextEncoder().encode(rawBody).byteLength > MAX_BODY_BYTES) {
    return jsonError(413, "payload too large");
  }

  let parsed;
  try {
    parsed = JSON.parse(rawBody);
  } catch {
    return jsonError(400, "invalid json");
  }

  const ping = validatePayload(parsed);
  if (!ping) {
    return jsonError(400, "invalid ping payload");
  }

  const day = now().toISOString().slice(0, 10);
  await env.DB.prepare(UPSERT_SQL).bind(day, ping.installId, ping.version).run();

  return new Response(null, { status: 204, headers: NO_STORE_HEADERS });
}

export default {
  fetch(request, env) {
    return handleRequest(request, env);
  },
};
