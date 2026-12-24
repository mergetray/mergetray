import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startPromoServer } from "./serve.mjs";

const PROMO_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(PROMO_DIR, "../../..");
const WORK_DIR = path.join(os.tmpdir(), "dingus-promo");
const OUTPUT_MP4 = process.env.OUT
  ? path.resolve(process.env.OUT)
  : path.join(REPO, "dingus-promo-v2.mp4");
const CHROME_BIN =
  process.env.CHROME_BIN || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const PORT = Number(process.env.PROMO_PORT || 1499);
const DEBUG_PORT = Number(process.env.PROMO_DEBUG_PORT || 9245);

const args = new Set(process.argv.slice(2));
const PREVIEW = args.has("--preview");
const CLEAN = args.has("--clean");
const FPS = Number(process.env.PROMO_FPS || 60);
const WIDTH = 1920;
const HEIGHT = 1080;
const CHUNK_SIZE = 300;

async function waitForBrowserWs(port, timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) {
        const info = await res.json();
        if (info.webSocketDebuggerUrl) return info.webSocketDebuggerUrl;
      }
    } catch {
      // retry
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error("Timed out waiting for Chrome DevTools");
}

class CDP {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.id = 0;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", () => resolve());
      this.ws.addEventListener("error", (e) => reject(e));
    });
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(String(event.data));
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.code}: ${msg.error.message}`));
        else resolve(msg.result);
      } else if (msg.method === "Runtime.exceptionThrown") {
        console.error("[PAGE EXCEPTION]", JSON.stringify(msg.params.exceptionDetails));
      }
    });
  }

  send(method, params = {}, sessionId, timeoutMs = 15000) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id);
          reject(new Error(`CDP timeout on ${method}`));
        }
      }, timeoutMs);
      this.pending.set(id, {
        resolve: (v) => {
          clearTimeout(timer);
          resolve(v);
        },
        reject: (e) => {
          clearTimeout(timer);
          reject(e);
        },
      });
      const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
      this.ws.send(JSON.stringify(payload));
    });
  }

  close() {
    this.ws.close();
  }
}

async function launchChrome(userDataDir) {
  const chrome = spawn(
    CHROME_BIN,
    [
      "--headless=new",
      `--remote-debugging-port=${DEBUG_PORT}`,
      `--user-data-dir=${userDataDir}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--use-gl=angle",
      "--use-angle=metal",
      "--enable-webgl",
      "--ignore-gpu-blocklist",
      `--window-size=${WIDTH},${HEIGHT}`,
      "--hide-scrollbars",
      "about:blank",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const browserWs = await waitForBrowserWs(DEBUG_PORT);
  const cdp = new CDP(browserWs);
  await cdp.ready;
  return { chrome, cdp };
}

async function openWorkerTab(cdp, url) {
  const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
  await cdp.send("Page.enable", {}, sessionId);
  await cdp.send("Runtime.enable", {}, sessionId);
  await cdp.send(
    "Emulation.setDeviceMetricsOverride",
    { width: WIDTH, height: HEIGHT, deviceScaleFactor: 1, mobile: false },
    sessionId,
  );
  await cdp.send("Page.navigate", { url }, sessionId);

  const waitStart = Date.now();
  while (Date.now() - waitStart < 15000) {
    const check = await cdp.send(
      "Runtime.evaluate",
      { expression: "Boolean(window.__promoReady)", returnByValue: true },
      sessionId,
    );
    if (check.result?.value === true) break;
    await new Promise((r) => setTimeout(r, 80));
  }

  const durRes = await cdp.send(
    "Runtime.evaluate",
    { expression: "window.__promoDuration", returnByValue: true },
    sessionId,
  );
  const duration = Number(durRes.result.value);
  if (!Number.isFinite(duration) || duration <= 0) {
    throw new Error("Worker tab failed to initialize");
  }
  return { targetId, sessionId, duration };
}

async function renderChunk(userDataDir, url, framesDir, indices) {
  const { chrome, cdp } = await launchChrome(userDataDir);
  try {
    const worker = await openWorkerTab(cdp, url);
    for (const idx of indices) {
      const t = idx / FPS;
      await cdp.send(
        "Runtime.evaluate",
        { expression: `window.__renderTime(${t.toFixed(6)});` },
        worker.sessionId,
      );
      const shot = await cdp.send(
        "Page.captureScreenshot",
        { format: "jpeg", quality: 95 },
        worker.sessionId,
      );
      const file = path.join(framesDir, `frame_${String(idx).padStart(5, "0")}.jpg`);
      fs.writeFileSync(file, Buffer.from(shot.data, "base64"));
    }
    return worker.duration;
  } finally {
    cdp.close();
    chrome.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 250));
  }
}

function ensureEncoderBinary() {
  const binPath = path.join(WORK_DIR, "encode_mp4");
  const srcPath = path.join(PROMO_DIR, "encode_mp4.swift");
  const needsBuild =
    !fs.existsSync(binPath) || fs.statSync(srcPath).mtimeMs > fs.statSync(binPath).mtimeMs;
  if (needsBuild) {
    console.log("Compiling native VideoToolbox encoder...");
    execFileSync("swiftc", ["-O", srcPath, "-o", binPath], { stdio: "inherit" });
  }
  return binPath;
}

async function main() {
  fs.mkdirSync(WORK_DIR, { recursive: true });
  const server = await startPromoServer();
  const userDataDir = path.join(WORK_DIR, "chrome-profile");
  fs.mkdirSync(userDataDir, { recursive: true });
  const url = `http://127.0.0.1:${PORT}/promo.html`;

  try {
    if (PREVIEW) {
      const { chrome, cdp } = await launchChrome(userDataDir);
      try {
        const worker = await openWorkerTab(cdp, url);
        const previewDir = path.join(WORK_DIR, "preview");
        fs.rmSync(previewDir, { recursive: true, force: true });
        fs.mkdirSync(previewDir, { recursive: true });
        const samples = [
          { name: "01-meet", t: 1.5 },
          { name: "02-wizard", t: 3.4 },
          { name: "03-agents", t: 5.1 },
          { name: "04-ask-reply", t: 10.6 },
          { name: "05-puts-agent", t: 16.5 },
          { name: "06-any-brain", t: 20.1 },
          { name: "07-pick-agent", t: 22.8 },
          { name: "08-set-limits", t: 25.0 },
          { name: "09-dock-left", t: 29.8 },
          { name: "10-fullscreen", t: 32.8 },
          { name: "11-need-space", t: 34.1 },
          { name: "12-poof", t: 35.0 },
          { name: "13-hes-back", t: 36.7 },
          { name: "14-end", t: 39.5 },
        ];
        const t0 = performance.now();
        for (const s of samples) {
          await cdp.send(
            "Runtime.evaluate",
            { expression: `window.__renderTime(${s.t});` },
            worker.sessionId,
          );
          const shot = await cdp.send(
            "Page.captureScreenshot",
            { format: "jpeg", quality: 94 },
            worker.sessionId,
          );
          fs.writeFileSync(path.join(previewDir, `${s.name}.jpg`), Buffer.from(shot.data, "base64"));
        }
        console.log(
          `Rendered ${samples.length} preview frames to ${previewDir} in ${((performance.now() - t0) / 1000).toFixed(2)}s`,
        );
      } finally {
        cdp.close();
        chrome.kill("SIGTERM");
      }
      return;
    }

    const framesDir = path.join(WORK_DIR, "frames");
    if (CLEAN) fs.rmSync(framesDir, { recursive: true, force: true });
    fs.mkdirSync(framesDir, { recursive: true });

    const duration = 41.0;
    const totalFrames = Math.round(duration * FPS);

    const missing = [];
    for (let i = 0; i < totalFrames; i++) {
      const file = path.join(framesDir, `frame_${String(i).padStart(5, "0")}.jpg`);
      if (!fs.existsSync(file) || fs.statSync(file).size < 1000) missing.push(i);
    }

    console.log(`Total frames: ${totalFrames} (${duration}s @ ${FPS}fps). Remaining: ${missing.length}`);

    const t0 = performance.now();
    let doneNow = 0;
    for (let offset = 0; offset < missing.length; offset += CHUNK_SIZE) {
      const chunk = missing.slice(offset, offset + CHUNK_SIZE);
      await renderChunk(userDataDir, url, framesDir, chunk);
      doneNow += chunk.length;
      const secs = (performance.now() - t0) / 1000;
      const rate = doneNow / secs;
      const eta = (missing.length - doneNow) / rate;
      console.log(
        `Rendered ${totalFrames - missing.length + doneNow}/${totalFrames} (${rate.toFixed(1)} fps, ETA ${eta.toFixed(1)}s)`,
      );
    }

    const encoderBin = ensureEncoderBinary();
    console.log("Encoding MP4 with VideoToolbox H.264...");
    execFileSync(
      encoderBin,
      [framesDir, OUTPUT_MP4, String(WIDTH), String(HEIGHT), String(FPS), "12000000"],
      { stdio: "inherit" },
    );
    const sizeMb = (fs.statSync(OUTPUT_MP4).size / (1024 * 1024)).toFixed(2);
    console.log(`Finished! ${OUTPUT_MP4} (${sizeMb} MB)`);
  } finally {
    await server.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
