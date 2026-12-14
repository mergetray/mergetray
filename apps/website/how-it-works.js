// Interactive "How MergeTray works" section: parallel streams, ready queue,
// adjustable workflow loop, and post-deploy monitor feeding back into the loop.

const STREAMS = [
  {
    id: "retries",
    source: "Linear",
    name: "Webhook retries",
    status: "monitoring",
    why: "Preview & review clean — ready to merge PR #412",
    action: "Merge PR →",
    nextState: "monitoring",
    activity: "Watching deploy",
  },
  {
    id: "guard",
    source: "Sentry",
    name: "Null guard",
    status: "running",
    why: "Plan written — ready for your go-ahead",
    action: "Approve plan →",
    nextState: "running",
    activity: "Fixing CI failure",
  },
  {
    id: "toolbar",
    source: "Manual",
    name: "Toolbar keys",
    status: "running",
    why: "Review comments addressed — ready to inspect",
    action: "Open review →",
    nextState: "monitoring",
    activity: "Build ⇄ review loop",
  },
  {
    id: "billing",
    source: "GitHub",
    name: "Billing CSV",
    status: "monitoring",
    why: "Deploy healthy · 0 errors after 20m",
    action: "Inspect →",
    nextState: "monitoring",
    activity: "Watching deploy",
  },
];

const READY_ORDER = ["retries", "guard", "toolbar"];

const STEPS = [
  { id: "plan", name: "Plan" },
  { id: "build", name: "Build" },
  { id: "review", name: "Review" },
  { id: "pr", name: "PR + CI" },
  { id: "monitor", name: "Monitor" },
];

const PRESETS = {
  manual: {
    plan: "human",
    build: "human",
    review: "human",
    pr: "human",
    monitor: "human",
  },
  semi: {
    plan: "human",
    build: "auto",
    review: "auto",
    pr: "human",
    monitor: "auto",
  },
  auto: {
    plan: "auto",
    build: "auto",
    review: "auto",
    pr: "auto",
    monitor: "auto",
  },
};

const HEALTHY_WAVE =
  "M0 20 L72 20 L80 9 L88 31 L96 20 L252 20 L260 9 L268 31 L276 20 L360 20";
const ALERT_WAVE =
  "M0 20 L48 20 L55 5 L62 35 L69 5 L76 35 L83 20 L228 20 L235 5 L242 35 L249 5 L256 35 L263 20 L360 20";

export function mountHowItWorks(section) {
  if (!section) return { update() {} };

  const trace = section.querySelector("#trace");
  const spine = section.querySelector("#spine");
  const spineFill = section.querySelector("#spine-fill");
  const lanesSvg = section.querySelector("#lanes-svg");
  const stage0 = section.querySelector("#stage-0");
  const stage1 = section.querySelector("#stage-1");
  const stage2 = section.querySelector("#stage-2");
  const stage3 = section.querySelector("#stage-3");
  const loopWrap = section.querySelector("#loop-wrap");
  const loopSvg = section.querySelector("#loop-svg");
  const loopNodes = section.querySelector("#loop-nodes");
  const surfaceSummary = section.querySelector("#surface-summary");
  const monToggle = section.querySelector("#mon-toggle");
  const monDot = section.querySelector("#mon-dot");
  const monStatusText = section.querySelector("#mon-status-text");
  const monFootLeft = section.querySelector("#mon-foot-left");
  const monFootRight = section.querySelector("#mon-foot-right");
  const monWave1 = section.querySelector("#mon-wave-1");
  const monWave2 = section.querySelector("#mon-wave-2");
  const presetButtons = [...section.querySelectorAll("[data-preset]")];
  const beats = [...section.querySelectorAll(".beat")];
  const pins = beats.map((beat) => beat.querySelector(".node-pin"));

  const streams = STREAMS.map((s) => ({ ...s }));
  let readyId = READY_ORDER[0];
  let modes = { ...PRESETS.semi };
  let activeIdx = 0;
  let loopedOnce = false;
  let pulseTimer = 0;
  let workflowVisible = false;
  let reachedCount = 1;
  let monitorAlert = false;

  const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

  function focusStream(id) {
    readyId = id;
    renderStreams();
    renderReadyQueue();
    requestAnimationFrame(drawParallelLanes);
  }

  function handleReadyStream(id) {
    const cur = streams.find((s) => s.id === id);
    if (!cur) return;
    cur.status = cur.nextState;
    cur.activity =
      cur.status === "monitoring" ? "Watching deploy" : "Build ⇄ review loop";

    const idx = READY_ORDER.indexOf(id);
    readyId = READY_ORDER[(idx + 1) % READY_ORDER.length];

    renderStreams();
    renderReadyQueue();
    requestAnimationFrame(drawParallelLanes);
  }

  function renderStreams() {
    const focusedId = stage0.contains(document.activeElement)
      ? document.activeElement.dataset.stream
      : null;
    stage0.innerHTML = streams
      .map((s) => {
        const isReady = s.id === readyId;
        const isMon = s.status === "monitoring";
        const cls = [
          "lane-card",
          isReady ? "needs-you" : isMon ? "healthy" : "",
        ]
          .filter(Boolean)
          .join(" ");
        const dot = isReady
          ? '<span class="dot-auto"></span>'
          : isMon
            ? '<span class="dot-ok"></span>'
            : '<span class="dot-working"></span>';
        const lbl = isReady
          ? "Ready for you"
          : isMon
            ? "Monitoring"
            : "Running";
        return `
          <button class="${cls}" data-stream="${s.id}" type="button" aria-pressed="${isReady}">
            <span class="lane-source">${s.source}</span>
            <span class="lane-name">${s.name}</span>
            <span class="lane-state">${dot}<span>${lbl}</span></span>
          </button>
        `;
      })
      .join("");

    if (focusedId) {
      stage0.querySelector(`[data-stream="${focusedId}"]`).focus();
    }
  }

  function renderReadyQueue() {
    const focused = stage1.contains(document.activeElement)
      ? document.activeElement
      : null;
    const ready = streams.filter((s) => s.id === readyId);
    const quiet = streams.filter((s) => s.id !== readyId);

    stage1.innerHTML = `
      <div class="queue-group">
        <div class="queue-label ready-lbl">
          <span>Ready for you</span>
          <span class="queue-count">${ready.length}</span>
        </div>
        ${ready
          .map(
            (s) => `
          <div class="ready-row">
            <div class="ready-row-left">
              <div class="ready-row-title">
                <span class="dot-auto"></span>
                <span>${s.name}</span>
              </div>
              <div class="ready-row-why">${s.why}</div>
            </div>
            <button class="ready-cta" data-act="${s.id}" type="button">${s.action}</button>
          </div>`,
          )
          .join("")}
      </div>
      <div class="queue-group">
        <div class="queue-label">
          <span>Moving on their own</span>
          <span class="queue-count">${quiet.length}</span>
        </div>
        <div class="quiet-list">
          ${quiet
            .map(
              (s) => `
            <button class="quiet-row" data-pick="${s.id}" type="button">
              <span>${s.name}</span>
              <span class="quiet-row-right">
                <span class="${s.status === "monitoring" ? "dot-ok" : "dot-working"}"></span>
                <span>${s.activity}</span>
              </span>
            </button>`,
            )
            .join("")}
        </div>
      </div>
    `;

    if (focused) {
      const pick = focused.dataset.pick;
      const selector =
        pick && pick !== readyId ? `[data-pick="${pick}"]` : "[data-act]";
      stage1.querySelector(selector).focus();
    }
  }

  stage0.addEventListener("click", (event) => {
    const button = event.target.closest("[data-stream]");
    if (button) focusStream(button.dataset.stream);
  });

  stage1.addEventListener("click", (event) => {
    const button = event.target.closest("[data-act], [data-pick]");
    if (!button) return;
    if (button.dataset.act) handleReadyStream(button.dataset.act);
    else focusStream(button.dataset.pick);
  });

  loopNodes.innerHTML = STEPS.map(
    (s) => `
      <button class="loop-btn" data-step="${s.id}" type="button">
        <span class="loop-btn-head">
          <span class="loop-btn-name">${s.name}</span>
          <span></span>
        </span>
        <span class="loop-btn-mode"></span>
      </button>
    `,
  ).join("");
  const loopButtons = [...loopNodes.querySelectorAll(".loop-btn")];

  loopNodes.addEventListener("click", (event) => {
    const button = event.target.closest("[data-step]");
    if (!button) return;
    const id = button.dataset.step;
    modes[id] = modes[id] === "auto" ? "human" : "auto";
    syncPresetButtons();
    renderLoopNodes();
    drawLoopLines();
    schedulePulse();
  });

  function renderLoopNodes() {
    for (const button of loopButtons) {
      const mode = modes[button.dataset.step];
      const auto = mode === "auto";
      button.dataset.mode = mode;
      button.setAttribute("aria-pressed", String(auto));
      button.querySelector(".loop-btn-head > :last-child").className = auto
        ? "dot-auto"
        : "dot-human";
      button.querySelector(".loop-btn-mode").textContent = auto
        ? "Auto"
        : "Human";
    }

    const humanSteps = STEPS.filter((s) => modes[s.id] === "human").map(
      (s) => s.name,
    );
    if (humanSteps.length === 0) {
      surfaceSummary.innerHTML =
        '<span class="dot-auto"></span><span>Runs end-to-end — surfaces in <strong>Ready for you</strong> only if something needs attention.</span>';
    } else {
      surfaceSummary.innerHTML = `<span class="dot-human"></span><span>Surfaces in <strong>Ready for you</strong> at: <strong>${humanSteps.join(", ")}</strong></span>`;
    }
  }

  function syncPresetButtons() {
    for (const btn of presetButtons) {
      const preset = PRESETS[btn.dataset.preset];
      const match = STEPS.every((s) => modes[s.id] === preset[s.id]);
      btn.setAttribute("aria-pressed", String(match));
    }
  }

  function drawLoopLines() {
    if (window.innerWidth <= 860) {
      loopSvg.innerHTML = "";
      return;
    }
    const wr = loopWrap.getBoundingClientRect();
    if (wr.width === 0) return;

    const boxes = loopButtons.map((el) => {
      const b = el.getBoundingClientRect();
      return {
        left: b.left - wr.left,
        right: b.right - wr.left,
        top: b.top - wr.top,
        cx: b.left - wr.left + b.width / 2,
        cy: b.top - wr.top + b.height / 2,
      };
    });

    let out = "";
    for (let i = 0; i < boxes.length - 1; i++) {
      const nextAuto = modes[STEPS[i + 1].id] === "auto";
      const col = nextAuto ? "var(--accent)" : "var(--lane)";
      const op = nextAuto ? 0.6 : 0.9;
      out += `<line x1="${boxes[i].right + 1}" y1="${boxes[i].cy}" x2="${boxes[i + 1].left - 3}" y2="${boxes[i + 1].cy}"
        stroke="${col}" stroke-opacity="${op}" stroke-width="1.15" ${nextAuto ? "" : 'stroke-dasharray="3 3.5"'} />`;
      out += `<polygon points="${boxes[i + 1].left - 2},${boxes[i + 1].cy} ${boxes[i + 1].left - 6},${boxes[i + 1].cy - 2.6} ${boxes[i + 1].left - 6},${boxes[i + 1].cy + 2.6}"
        fill="${col}" fill-opacity="${op}" />`;
    }

    const buildBox = boxes[1];
    const reviewBox = boxes[2];
    const loopAuto = modes.build === "auto" && modes.review === "auto";
    const col = loopAuto ? "var(--accent)" : "var(--muted)";
    const op = loopAuto ? 0.65 : 0.55;
    const yTop = Math.max(11, buildBox.top - 20);
    out += `
      <path d="M ${reviewBox.cx} ${reviewBox.top} C ${reviewBox.cx} ${yTop}, ${buildBox.cx} ${yTop}, ${buildBox.cx} ${buildBox.top}"
        fill="none" stroke="${col}" stroke-opacity="${op}" stroke-width="1.15" ${loopAuto ? "" : 'stroke-dasharray="3 3.5"'} />
      <polygon points="${buildBox.cx},${buildBox.top - 1} ${buildBox.cx - 3},${buildBox.top - 6} ${buildBox.cx + 3},${buildBox.top - 6}"
        fill="${col}" fill-opacity="${op}" />
      <text x="${(buildBox.cx + reviewBox.cx) / 2}" y="${yTop - 4}" text-anchor="middle"
        fill="${col}" font-family="var(--mono)" font-size="10">loop</text>
    `;
    loopSvg.innerHTML = out;
  }

  function schedulePulse() {
    window.clearTimeout(pulseTimer);
    const playing =
      workflowVisible &&
      document.visibilityState === "visible" &&
      !reduceMotion.matches;
    const curMode = modes[STEPS[activeIdx].id];
    loopButtons.forEach((button, i) => {
      const active = playing && i === activeIdx;
      button.classList.toggle("pulse", active && curMode === "auto");
      button.classList.toggle("waiting", active && curMode === "human");
    });
    if (!playing) return;

    const delay = curMode === "auto" ? 1350 : 2250;
    pulseTimer = window.setTimeout(() => {
      if (activeIdx === 2 && !loopedOnce) {
        loopedOnce = true;
        activeIdx = 1;
      } else {
        activeIdx = (activeIdx + 1) % STEPS.length;
        if (activeIdx === 0) loopedOnce = false;
      }
      schedulePulse();
    }, delay);
  }

  for (const btn of presetButtons) {
    btn.addEventListener("click", () => {
      modes = { ...PRESETS[btn.dataset.preset] };
      activeIdx = 0;
      loopedOnce = false;
      syncPresetButtons();
      renderLoopNodes();
      drawLoopLines();
      schedulePulse();
    });
  }

  function updateMonitorUI() {
    stage3.classList.toggle("alert-active", monitorAlert);
    monToggle.classList.toggle("alert", monitorAlert);
    monToggle.setAttribute("aria-pressed", String(monitorAlert));
    monDot.className = monitorAlert ? "dot-auto" : "dot-ok";
    monStatusText.textContent = monitorAlert
      ? "Alert · waking loop"
      : "Healthy";
    monFootLeft.textContent = monitorAlert
      ? "Regression spotted — signaling workflow above"
      : "Production · Latency · Errors";
    monFootRight.textContent = monitorAlert
      ? "Returning to workflow ↑"
      : "Feeds back to workflow ↑";

    const wave = monitorAlert ? ALERT_WAVE : HEALTHY_WAVE;
    const stroke = monitorAlert ? "var(--accent)" : "var(--ok)";
    monWave1.setAttribute("d", wave);
    monWave2.setAttribute("d", wave);
    monWave1.setAttribute("stroke", stroke);
    monWave2.setAttribute("stroke", stroke);
    drawParallelLanes();
  }

  monToggle.addEventListener("click", () => {
    monitorAlert = !monitorAlert;
    updateMonitorUI();
  });

  function drawParallelLanes() {
    if (window.innerWidth <= 860) {
      lanesSvg.innerHTML = "";
      return;
    }

    const tr = trace.getBoundingClientRect();
    if (tr.width === 0) return;

    const stages = [stage0, stage1, stage2, stage3].map((el) => {
      const r = el.getBoundingClientRect();
      return {
        left: r.left - tr.left,
        right: r.right - tr.left,
        top: r.top - tr.top,
        bottom: r.bottom - tr.top,
        cy: r.top - tr.top + r.height / 2,
      };
    });

    const laneCards = [...stage0.querySelectorAll(".lane-card")];
    const laneXs = laneCards.map((card) => {
      const r = card.getBoundingClientRect();
      return r.left - tr.left + r.width / 2;
    });

    let out = "";

    // 4 parallel lines from Beat 1 cards -> Beat 2 Ready Queue
    laneCards.forEach((_, i) => {
      const x = laneXs[i];
      const s = streams[i];
      const isReady = s.id === readyId;
      const isMon = s.status === "monitoring";
      const col = isReady
        ? "var(--accent)"
        : isMon
          ? "var(--ok)"
          : "var(--lane)";
      const op = isReady ? 0.8 : isMon ? 0.48 : 0.7;
      const sw = isReady ? 1.3 : 1;
      out += `<line x1="${x}" y1="${stages[0].bottom + 1}" x2="${x}" y2="${stages[1].top - 3}"
        stroke="${col}" stroke-opacity="${op}" stroke-width="${sw}" />`;
      out += `<polygon points="${x},${stages[1].top - 1} ${x - 3},${stages[1].top - 6} ${x + 3},${stages[1].top - 6}"
        fill="${col}" fill-opacity="${op}" />`;
    });

    // Beat 2 -> Beat 3 & Beat 3 -> Beat 4 parallel lanes
    for (let seg = 1; seg < stages.length - 1; seg++) {
      const from = stages[seg];
      const to = stages[seg + 1];
      const lit = reachedCount > seg + 1;
      laneXs.forEach((x, i) => {
        const s = streams[i];
        const isReady = s.id === readyId;
        const isMon = s.status === "monitoring";
        const col =
          lit && isReady
            ? "var(--accent)"
            : lit && isMon
              ? "var(--ok)"
              : "var(--lane)";
        const op = lit && isReady ? 0.72 : lit && isMon ? 0.42 : 0.55;
        const sw = lit && isReady ? 1.25 : 1;
        out += `<line x1="${x}" y1="${from.bottom + 1}" x2="${x}" y2="${to.top - 3}"
          stroke="${col}" stroke-opacity="${op}" stroke-width="${sw}" />`;
        out += `<polygon points="${x},${to.top - 1} ${x - 2.6},${to.top - 5.5} ${x + 2.6},${to.top - 5.5}"
          fill="${col}" fill-opacity="${op}" />`;
      });
    }

    // Return feedback path: Post-deploy monitor (stage 3) -> Workflow (stage 2)
    const wf = stages[2];
    const mon = stages[3];
    const rx = Math.max(wf.right, mon.right) + 22;
    const rad = 8;
    const fbHot = monitorAlert || reachedCount >= 4;
    const fbCol = fbHot ? "var(--accent)" : "var(--lane)";
    const fbOp = monitorAlert ? 0.9 : fbHot ? 0.55 : 0.7;
    const fbWidth = monitorAlert ? 1.45 : 1.15;
    const fbDash = monitorAlert ? "" : 'stroke-dasharray="4 4"';

    const d = [
      `M ${mon.right + 1} ${mon.cy}`,
      `L ${rx - rad} ${mon.cy}`,
      `Q ${rx} ${mon.cy} ${rx} ${mon.cy - rad}`,
      `L ${rx} ${wf.cy + rad}`,
      `Q ${rx} ${wf.cy} ${rx - rad} ${wf.cy}`,
      `L ${wf.right + 4} ${wf.cy}`,
    ].join(" ");

    out += `<path d="${d}" fill="none" stroke="${fbCol}" stroke-opacity="${fbOp}" stroke-width="${fbWidth}" ${fbDash} />`;
    out += `<polygon points="${wf.right + 1},${wf.cy} ${wf.right + 7},${wf.cy - 3.2} ${wf.right + 7},${wf.cy + 3.2}"
      fill="${fbCol}" fill-opacity="${fbOp}" />`;

    lanesSvg.innerHTML = out;
  }

  function updateSpine() {
    const tr = trace.getBoundingClientRect();
    if (tr.width === 0) return;

    const pinYs = pins.map((pin) => {
      const pr = pin.getBoundingClientRect();
      return pr.top - tr.top + pr.height / 2;
    });
    const firstY = pinYs[0];
    const lastY = pinYs[pinYs.length - 1];
    const len = Math.max(1, lastY - firstY);

    spine.style.top = `${firstY}px`;
    spine.style.height = `${len}px`;

    const scrollY = window.scrollY;
    const vh = window.innerHeight;
    const maxScroll = Math.max(0, document.documentElement.scrollHeight - vh);
    const firstDoc = scrollY + tr.top + firstY;
    const lastDoc = scrollY + tr.top + lastY;

    const startScroll = Math.max(0, firstDoc - vh * 0.62);
    const naturalEnd = lastDoc - vh * 0.45;
    const endScroll = Math.min(naturalEnd, maxScroll);

    let t = 0;
    if (maxScroll <= 2) {
      t = 1;
    } else if (endScroll <= startScroll + 1) {
      t = Math.max(0, Math.min(1, scrollY / maxScroll));
    } else {
      t = Math.max(
        0,
        Math.min(1, (scrollY - startScroll) / (endScroll - startScroll)),
      );
    }

    const fillPx = t * len;
    spineFill.style.height = `${fillPx}px`;

    let nextReached = 1;
    beats.forEach((beat, i) => {
      const offset = pinYs[i] - firstY;
      const reached = i === 0 || fillPx >= offset - 4;
      beat.classList.toggle("reached", reached);
      if (reached) nextReached = i + 1;
    });

    if (nextReached !== reachedCount) {
      reachedCount = nextReached;
      drawParallelLanes();
    }
  }

  const update = () => {
    updateSpine();
    drawLoopLines();
    drawParallelLanes();
  };

  window.addEventListener("scroll", updateSpine, { passive: true });
  window.addEventListener("resize", update);
  reduceMotion.addEventListener("change", schedulePulse);
  document.addEventListener("visibilitychange", schedulePulse);
  const workflowObserver = new IntersectionObserver(([entry]) => {
    workflowVisible = entry.isIntersecting;
    schedulePulse();
  });
  workflowObserver.observe(stage2);

  if (typeof ResizeObserver !== "undefined") {
    const observer = new ResizeObserver(update);
    observer.observe(trace);
  }
  document.fonts?.ready.then(update);

  renderStreams();
  renderReadyQueue();
  renderLoopNodes();
  requestAnimationFrame(update);

  return { update };
}
