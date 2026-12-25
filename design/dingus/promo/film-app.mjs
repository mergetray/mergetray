// Films the real app, one exact 16 ms step at a time: node film-app.mjs [ask|place|settings]
import { mkdirSync, rmSync } from "node:fs";
import { chromium } from "playwright";

const STEP = 16;
const START = new Date("2026-12-23T10:00:00").getTime();
const FAB = { x: 816, y: 816 };
const at = (box) => ({ x: box.x + box.width / 2, y: box.y + box.height / 2 });

async function open(browser, { width = 900, height = 900, scale = 2.4, fab }) {
  const storage = { "mergetray.oracleFabPos": JSON.stringify(fab) };
  const context = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: scale,
    colorScheme: "dark",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on("pageerror", (error) => console.log("page error:", error.message));
  await page.addInitScript((stored) => {
    let seed = 7;
    Math.random = () => {
      seed = (seed * 16807) % 2147483647;
      return seed / 2147483647;
    };
    for (const [key, value] of Object.entries(stored)) localStorage.setItem(key, value);
  }, storage);
  await page.clock.install({ time: START });
  await page.goto("http://localhost:5287/");
  await page.waitForTimeout(3500);
  await page.addStyleTag({
    content: `.status-mock{visibility:hidden}
      #cursor{position:fixed;inset:0 auto auto 0;margin:0;padding:0;border:0;background:none;overflow:visible;z-index:99999;pointer-events:none;width:30px;filter:drop-shadow(0 2px 4px rgb(0 0 0/.5))}`,
  });
  await page.evaluate(() => {
    const cursor = document.createElement("div");
    cursor.id = "cursor";
    cursor.popover = "manual";
    cursor.innerHTML =
      '<svg viewBox="0 0 24 24" width="30"><path d="M4 2l15 13.2-6.9.6 4 7.4-3.1 1.5-3.8-7.6L4 21.6z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
    document.body.append(cursor);
    // The browser's own animations run on real time, so they're stepped by hand.
    const seen = new WeakSet();
    globalThis.__step = (ms) => {
      for (const animation of document.getAnimations()) {
        const end = animation.effect.getComputedTiming().endTime;
        if (!seen.has(animation)) {
          seen.add(animation);
          animation.pause();
          animation.currentTime = 0;
          continue;
        }
        const next = Number(animation.currentTime ?? 0) + ms;
        if (Number.isFinite(end) && next >= Number(end)) animation.finish();
        else animation.currentTime = next;
      }
    };
  });
  const now = await page.evaluate(() => Date.now());
  await page.clock.pauseAt(Math.ceil((now + 200) / STEP) * STEP);
  return page;
}

function camera(page, name) {
  const dir = `/tmp/dingus-promo/clips/${name}`;
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  let frame = 0;
  let mouse = { x: 620, y: 520 };
  const marks = {};
  const place = async (point) => {
    mouse = point;
    await page.mouse.move(point.x, point.y);
    await page.evaluate(({ x, y }) => {
      document.getElementById("cursor").style.transform = `translate(${x - 5}px, ${y - 3}px)`;
    }, point);
  };
  const shoot = async () => {
    await page.clock.runFor(STEP);
    await page.evaluate((ms) => {
      globalThis.__step(ms);
      // Menus open in the browser's top layer, so the pointer goes there too, last.
      const cursor = document.getElementById("cursor");
      cursor.hidePopover();
      cursor.showPopover();
      return new Promise((done) => {
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = () => done(null);
        port2.postMessage(null);
      });
    }, STEP);
    await page.screenshot({
      path: `${dir}/${String(frame).padStart(4, "0")}.jpg`,
      type: "jpeg",
      quality: 93,
    });
    frame += 1;
  };
  return {
    /** The app without him, for the film's own Dingus to land in. */
    async empty() {
      const style = await page.addStyleTag({ content: ".oracle-fab,#cursor{visibility:hidden}" });
      await page.screenshot({ path: `${dir}/empty.jpg`, type: "jpeg", quality: 93 });
      await style.evaluate((element) => element.remove());
    },
    hideCursor: () => page.addStyleTag({ content: "#cursor{visibility:hidden}" }),
    mark: (label) => (marks[label] = frame),
    place,
    async wait(seconds) {
      for (let i = 0; i < Math.round((seconds * 1000) / STEP); i += 1) await shoot();
    },
    async glide(to, seconds) {
      const from = mouse;
      const frames = Math.round((seconds * 1000) / STEP);
      for (let i = 1; i <= frames; i += 1) {
        const t = i / frames;
        const e = t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2;
        await place({ x: from.x + (to.x - from.x) * e, y: from.y + (to.y - from.y) * e });
        await shoot();
      }
    },
    async click() {
      await page.mouse.down();
      await shoot();
      await page.mouse.up();
      await shoot();
    },
    async type(text, framesPerKey) {
      for (const key of text) {
        await page.keyboard.type(key);
        for (let i = 0; i < framesPerKey; i += 1) await shoot();
      }
    },
    done: () => console.log(name, frame, "frames", JSON.stringify(marks)),
  };
}

/** What he says when asked what needs you, true of the demo's streams. */
const scriptAnswer = (page) =>
  page.evaluate(() => {
    const film = globalThis.__film;
    film.scriptedReplies.set("What needs me?", (m, turn) =>
      setTimeout(
        () =>
          film.finishTurn(
            m,
            turn,
            "**Three things:**\n\n1. **Keyboard navigation** is waiting for your approval\n2. **Add gift cards** is ready to review\n3. **#99** is ready to merge",
          ),
        900,
      ),
    );
  });

const clips = {
  async ask(browser) {
    const page = await open(browser, { fab: FAB });
    // Room in the sidebar for the stream he starts.
    await page.getByRole("button", { name: /^Needs you/ }).first().click();
    await page.clock.runFor(1600);
    await scriptAnswer(page);
    await page.evaluate(() => {
      const film = globalThis.__film;
      film.scriptedReplies.set("Fix the flaky checkout test", (m, turn) =>
        setTimeout(() => {
          const { stream } = film.execute({
            type: "create_stream",
            title: "Fix flaky checkout test",
            intent: "",
            repositoryId: film.repositories[0].repository.id,
            parentId: null,
            source: null,
          });
          film.execute({
            type: "start_session",
            streamId: stream.id,
            provider: "claude_code",
            prompt: "hang Fix the flaky checkout test",
            files: [],
            model: null,
            effort: null,
            executionPolicy: { kind: "ordinary" },
          });
          film.finishTurn(m, turn, "On it. I opened a stream and put **Claude Code** to work.");
        }, 900),
      );
    });
    const cam = camera(page, "ask");
    await cam.empty();
    await cam.place({ x: 560, y: 560 });
    await cam.wait(0.3);
    await cam.glide({ x: FAB.x + 32, y: FAB.y + 34 }, 0.6);
    await cam.wait(0.35);
    cam.mark("open");
    await cam.click();
    await cam.wait(0.6);
    cam.hideCursor();
    cam.mark("type");
    await cam.type("What needs me?", 3);
    await cam.wait(0.15);
    cam.mark("send");
    await page.keyboard.press("Enter");
    await cam.wait(4.6);
    cam.mark("type2");
    await cam.type("Fix the flaky checkout test", 2);
    await cam.wait(0.15);
    cam.mark("send2");
    await page.keyboard.press("Enter");
    await cam.wait(4.8);
    cam.done();
  },
  async place(browser) {
    const FAB = { x: 884, y: 624 };
    const page = await open(browser, { width: 960, height: 700, scale: 2.2, fab: FAB });
    await scriptAnswer(page);
    // A chat already under way, closed again before filming.
    await page.locator(".oracle-fab").click();
    await page.clock.runFor(900);
    await page.keyboard.type("What needs me?");
    await page.clock.runFor(100);
    await page.keyboard.press("Enter");
    for (let i = 0; i < 40; i += 1) {
      await page.clock.runFor(160);
      await page.evaluate(() => globalThis.__step(160));
    }
    await page.evaluate(() => document.querySelector("[aria-label='Close Oracle']").click());
    for (let i = 0; i < 20; i += 1) {
      await page.clock.runFor(160);
      await page.evaluate(() => globalThis.__step(160));
    }
    const cam = camera(page, "place");
    await cam.empty();
    const press = async (label, seconds) => {
      const target = page.getByRole("button", { name: label, exact: true });
      await cam.glide(at(await target.boundingBox()), seconds);
      await cam.click();
    };
    const pick = async (label) => {
      const item = page.getByRole("menuitem", { name: label });
      await cam.glide(at(await item.boundingBox()), 0.22);
      cam.mark(label);
      await cam.click();
      await cam.wait(0.85);
    };
    await cam.place({ x: FAB.x + 32, y: FAB.y + 34 });
    await page.mouse.down();
    await page.mouse.up();
    await page.clock.runFor(1600);
    await cam.wait(1.2);
    cam.mark("drag");
    await page.mouse.down();
    await cam.glide({ x: 60, y: 70 }, 1.0);
    await page.mouse.up();
    await cam.wait(0.5);
    await press("Dock Dingus", 0.35);
    await cam.wait(0.12);
    await pick("Dock left");
    await press("Dock Dingus", 0.35);
    await cam.wait(0.12);
    await pick("Dock right");
    cam.mark("expand");
    await press("Expand Oracle", 0.35);
    await cam.wait(1.2);
    cam.done();
  },
  async settings(browser) {
    const page = await open(browser, { fab: FAB });
    await page.getByRole("button", { name: /^Settings/ }).first().click();
    await page.clock.runFor(1500);
    await page.getByText("Oracle agent").first().scrollIntoViewIfNeeded();
    await page.clock.runFor(500);
    const cam = camera(page, "settings");
    const button = (text) => page.locator("button[aria-haspopup=listbox]").filter({ hasText: text }).last();
    await cam.place({ x: 760, y: 610 });
    await cam.wait(0.3);
    await cam.glide(at(await button("Claude Code").boundingBox()), 0.4);
    await cam.click();
    await cam.wait(0.3);
    for (const name of ["Pi", "Codex"]) {
      const option = page.getByRole("option", { name, exact: true });
      await cam.glide(at(await option.boundingBox()), 0.35);
      await cam.wait(0.15);
    }
    await cam.click();
    await cam.wait(0.4);
    await cam.glide(at(await button("Approval ·").boundingBox()), 0.4);
    cam.mark("approval");
    await cam.click();
    await cam.wait(1.2);
    cam.done();
  },
};

const names = process.argv.slice(2);
const browser = await chromium.launch({
  executablePath: process.env.CH,
  args: ["--use-angle=metal"],
});
await Promise.all((names.length > 0 ? names : Object.keys(clips)).map((name) => clips[name](browser)));
await browser.close();
