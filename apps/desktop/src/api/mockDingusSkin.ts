/**
 * The browser preview has no agent, so its skin maker writes this orb: a real
 * skin, run in the same sandboxed worker as any other. Words for colors in the
 * description or the change pick its color, so refining visibly does something.
 */

const COLORS: Record<string, string> = {
  red: "#ef4444",
  orange: "#f97316",
  yellow: "#facc15",
  green: "#22c55e",
  teal: "#14b8a6",
  blue: "#3b82f6",
  purple: "#a855f7",
  pink: "#ec4899",
  white: "#e5e7eb",
};

/** The color the words ask for last, or blue. */
function colorFor(words: string): string {
  let found = { at: -1, color: COLORS["blue"] ?? "#3b82f6" };
  for (const [name, color] of Object.entries(COLORS)) {
    const at = words.toLowerCase().lastIndexOf(name);
    if (at > found.at) found = { at, color };
  }
  return found.color;
}

/** What the orb leaves out of what was asked, as the real maker would say so. */
function leftOutFor(words: string): string[] {
  const asked = words.toLowerCase();
  const items: string[] = [];
  if (/cursor|pointer|mouse/.test(asked)) {
    items.push(
      "Eyes that follow the cursor: a skin doesn't get the pointer's position. The eyes glance around on their own instead.",
    );
  }
  if (/backdrop|background|scene/.test(asked)) {
    items.push("A backdrop: a skin draws only itself. It glows softly instead.");
  }
  return items;
}

export function mockSkinSource(description: string, feedback: string | null): string {
  const words = `${description} ${feedback ?? ""}`;
  const items = leftOutFor(words);
  const header =
    items.length === 0 ? "" : `/* Left out:\n${items.map((item) => `- ${item}`).join("\n")}\n*/\n`;
  return header + ORB.replace("__COLOR__", colorFor(words));
}

/** Roughly the core's reading of a skin's opening "Left out" comment. */
export function mockLeftOut(source: string): string[] {
  const match = /^\s*\/\*\s*Left out:\n([\s\S]*?)\*\//i.exec(source);
  if (match === null) return [];
  return (match[1] ?? "")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.startsWith("-"))
    .map((line) => line.slice(1).trim());
}

const ORB = `export default function skin(context) {
  const { THREE, canvas, requestFrame, cancelFrame } = context;
  const BLEED = 1.65;
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
  renderer.setClearColor(0x000000, 0);
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(30, 1, 0.1, 20);
  camera.position.z = 3.2 / Math.tan((15 * Math.PI) / 180) / 2;

  const body = new THREE.Color("__COLOR__");
  const orb = new THREE.Mesh(
    new THREE.SphereGeometry(0.62, 48, 32),
    new THREE.MeshStandardMaterial({ color: body, roughness: 0.35, metalness: 0.1, emissive: body, emissiveIntensity: 0.15 }),
  );
  scene.add(orb);
  const eyes = new THREE.Group();
  for (const x of [-0.2, 0.2]) {
    const eye = new THREE.Mesh(new THREE.SphereGeometry(0.08, 16, 12), new THREE.MeshBasicMaterial({ color: 0x111827 }));
    eye.position.set(x, 0.1, 0.57);
    eyes.add(eye);
  }
  orb.add(eyes);
  const halo = new THREE.Mesh(
    new THREE.RingGeometry(0.72, 0.95, 64),
    new THREE.MeshBasicMaterial({ color: new THREE.Color(context.accent || "#f59e0b"), transparent: true, opacity: 0, side: THREE.DoubleSide }),
  );
  scene.add(halo);
  scene.add(new THREE.HemisphereLight(0xffffff, 0x334155, 1.6));
  const key = new THREE.DirectionalLight(0xffffff, 1.8);
  key.position.set(-2, 3, 4);
  scene.add(key);

  let size = context.size;
  let mood = context.mood;
  let still = context.reducedMotion;
  let focused = context.focused;
  let thinking = mood === "thinking" ? 1 : 0;
  let calling = mood === "calling" ? 1 : 0;
  let spin = null;
  let hop = 0;
  let frame = null;
  let last = 0;
  let time = 0;

  const fit = (next, ratio) => {
    size = next;
    renderer.setPixelRatio(ratio);
    renderer.setSize(size * BLEED, size * BLEED, false);
  };
  fit(size, context.pixelRatio);

  const toward = (value, target, dt) => value + (target - value) * Math.min(1, dt * 4);
  const draw = () => {
    const pulse = 0.5 + 0.5 * Math.sin(time * 3);
    orb.position.y = still ? 0 : Math.sin(time * 1.6) * 0.06 + Math.sin(Math.min(1, hop) * Math.PI) * 0.35;
    orb.scale.setScalar(1 + thinking * 0.06 * pulse);
    orb.material.emissiveIntensity = 0.15 + thinking * 0.5 * pulse;
    orb.rotation.y = spin === null ? (still ? 0 : Math.sin(time * 0.7) * 0.25) : spin.angle;
    halo.material.opacity = calling * (still ? 0.9 : 0.45 + 0.5 * pulse);
    halo.scale.setScalar(1 + calling * (still ? 0.05 : 0.12 * pulse));
    renderer.render(scene, camera);
  };
  const busy = () => spin !== null || hop > 0 || mood !== "idle" || thinking > 0.001 || calling > 0.001;
  const tick = (now) => {
    const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
    last = now;
    time += dt;
    thinking = toward(thinking, mood === "thinking" ? 1 : 0, dt);
    calling = toward(calling, mood === "calling" ? 1 : 0, dt);
    if (spin !== null) {
      spin.elapsed += dt;
      const t = Math.min(1, spin.elapsed / spin.seconds);
      spin.angle = spin.turns * Math.PI * 2 * (t < 0.5 ? 2 * t * t : 1 - (2 - 2 * t) ** 2 / 2);
      if (t >= 1) spin = null;
    }
    if (hop > 0) hop = hop + dt * 2.5 >= 1 ? 0 : hop + dt * 2.5;
    draw();
    frame = !still && (busy() || focused) ? requestFrame(tick) : null;
  };
  const wake = () => {
    if (frame !== null || still) return;
    last = performance.now();
    frame = requestFrame(tick);
  };
  const settle = () => {
    if (still) {
      if (frame !== null) cancelFrame(frame);
      frame = null;
      spin = null;
      hop = 0;
      thinking = mood === "thinking" ? 1 : 0;
      calling = mood === "calling" ? 1 : 0;
      draw();
    } else wake();
  };
  draw();
  settle();

  return {
    setMood(next) { mood = next; settle(); },
    whirl(turns) {
      if (still || spin !== null) return;
      spin = { turns: turns * (Math.random() < 0.5 ? 1 : -1), seconds: 0.9 + 0.25 * turns, elapsed: 0, angle: 0 };
      wake();
    },
    bounce() { if (still) return; hop = 0.001; wake(); },
    resize(next, ratio) { fit(next, ratio); draw(); },
    setReducedMotion(next) { still = next; settle(); },
    setFocused(next) { focused = next; if (focused) wake(); },
    setAccent(accent) { halo.material.color.set(accent); if (still) draw(); },
    dispose() {
      if (frame !== null) cancelFrame(frame);
      frame = null;
      scene.traverse((object) => {
        if (object.geometry) object.geometry.dispose();
        if (object.material) object.material.dispose();
      });
      renderer.dispose();
      renderer.forceContextLoss();
    },
  };
}
`;
