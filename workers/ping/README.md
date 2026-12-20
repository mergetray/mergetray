# MergeTray Ping Receiver

Minimal Cloudflare Worker + D1 receiver for MergeTray desktop app pings.

- Endpoint: `POST /ping` with `{ "installId": "<uuidv4>", "version": "<semver>" }`
- Health check: `GET /health`
- Storage: one D1 table (`daily_installs`) keyed by `(day, install_id)` in UTC. No IP addresses are read or stored.

## Test locally

```sh
node --test workers/ping/src/index.test.mjs
```

## Deploy

```sh
cd workers/ping
npx wrangler d1 migrations apply mergetray-pings --remote
npx wrangler deploy
```

## Useful SQL queries

Run against remote D1 with:

```sh
cd workers/ping
npx wrangler d1 execute mergetray-pings --remote --command "<SQL>"
```

**Daily active installs (DAU):**
```sql
SELECT day, COUNT(*) AS dau, SUM(launches) AS launches
FROM daily_installs
GROUP BY day
ORDER BY day DESC
LIMIT 30;
```

**Rolling 7-day WAU and 30-day MAU:**
```sql
SELECT
  (SELECT COUNT(DISTINCT install_id) FROM daily_installs WHERE day >= date('now', '-6 days')) AS wau,
  (SELECT COUNT(DISTINCT install_id) FROM daily_installs WHERE day >= date('now', '-29 days')) AS mau;
```

**Version breakdown (last 7 days):**
```sql
SELECT version, COUNT(DISTINCT install_id) AS installs
FROM daily_installs
WHERE day >= date('now', '-6 days')
GROUP BY version
ORDER BY installs DESC;
```
