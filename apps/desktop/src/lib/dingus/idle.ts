const TAU = Math.PI * 2;
/** How long his fidgeting runs before it repeats. */
export const IDLE_SECONDS = 26;

/** Swells from 0 to 1 and back over `length` seconds from `start`. */
function swell(time: number, start: number, length: number) {
  const t = (time - start) / length;
  return t <= 0 || t >= 1 ? 0 : Math.sin(t * Math.PI) ** 2;
}

/**
 * Dingus waiting for you to say something: slow breaths, a sigh, a raised brow, a
 * sniff, and his moustache shuffling side to side. His body barely moves: it rises and
 * settles with each breath, sways slowly, and shifts its weight now and then. Lifts and shifts are in scene
 * units, tilts in radians, and `blink` is 1 with his eyes shut.
 */
export function idlePose(seconds: number) {
  const time = seconds % IDLE_SECONDS;
  // Whole numbers of waves, so the loop has no seam.
  const wave = (count: number, phase = 0) => Math.sin((TAU * count * time) / IDLE_SECONDS + phase);

  const breath = wave(7);
  const sigh = swell(time, 3.5, 3);
  const raise = swell(time, 8.8, 2.4);
  const sniff = swell(time, 13, 0.4) + swell(time, 13.5, 0.4);
  const shuffle = swell(time, 16, 4) * Math.sin(TAU * 0.75 * (time - 16));
  const slump = swell(time, 20.5, 4.5);
  // One way, then later the other, like settling from foot to foot.
  const shift = swell(time, 9.5, 3.5) - swell(time, 22, 3);
  const blink = Math.max(
    ...[2.2, 7, 11.6, 12, 18.5, 23].map((start) => swell(time, start, 0.24)),
    // Heavy lids as he slumps.
    slump * 0.45,
  );

  return {
    leftBrowLift: 0.008 * breath + 0.035 * sigh - 0.02 * raise - 0.03 * slump,
    leftBrowTilt: 0.03 * wave(3) + 0.12 * sigh - 0.08 * raise + 0.1 * slump,
    rightBrowLift: 0.008 * breath + 0.03 * sigh + 0.055 * raise - 0.03 * slump,
    rightBrowTilt: 0.03 * wave(4, 1) - 0.12 * sigh + 0.1 * raise - 0.1 * slump,
    noseLift: 0.007 * breath + 0.022 * sigh + 0.03 * sniff - 0.012 * slump,
    noseShift: 0.035 * shuffle,
    noseSquash: 0.012 * breath + 0.05 * sniff,
    mouthLift: 0.01 * breath + 0.035 * sigh + 0.014 * sniff - 0.02 * slump,
    mouthShift: 0.045 * shuffle,
    /** Turns the curls up (positive) or lets them droop. */
    leftCurl: 0.014 * wave(5) + 0.06 * sigh + 0.05 * shuffle - 0.04 * slump,
    rightCurl: 0.014 * wave(5, 0.6) + 0.06 * sigh - 0.05 * shuffle - 0.04 * slump,
    blink,
    hop: 0,
    lean: 0.012 * wave(2, 0.4) + 0.014 * shift,
    /** Squashes him down (positive) or stretches him up. */
    squash: 0.005 * breath - 0.006 * sigh + 0.006 * slump,
  };
}

export type IdlePose = ReturnType<typeof idlePose>;

/** How long his thinking bounce runs before it repeats. */
export const THINK_SECONDS = 6.4;
const BOUNCES = 8;

/** Dingus thinking: bouncing and rocking, brows working, moustache twitching. */
export function thinkPose(seconds: number): IdlePose {
  const time = seconds % THINK_SECONDS;
  const wave = (count: number, phase = 0) => Math.sin((TAU * count * time) / THINK_SECONDS + phase);
  const air = Math.abs(wave(BOUNCES / 2));
  // Only near the ground, so he gives a little as he lands.
  const landing = (1 - air) ** 3;
  const blink = Math.max(swell(time, 1.7, 0.2), swell(time, 4.9, 0.2));

  return {
    leftBrowLift: 0.03 * wave(3) + 0.02 * air,
    leftBrowTilt: 0.14 * wave(3, 0.5),
    rightBrowLift: 0.035 * wave(2, 2) + 0.02 * air,
    rightBrowTilt: 0.14 * wave(2, 2.6),
    noseLift: 0.02 * air - 0.012 * landing,
    noseShift: 0.014 * wave(3, 1),
    noseSquash: 0.05 * landing,
    mouthLift: 0.018 * air - 0.022 * landing,
    mouthShift: 0.018 * wave(3, 1),
    leftCurl: 0.09 * landing - 0.05 * air + 0.03 * wave(5),
    rightCurl: 0.09 * landing - 0.05 * air + 0.03 * wave(5, 2),
    blink,
    hop: 0.17 * air,
    lean: 0.075 * wave(BOUNCES / 4),
    squash: 0.05 * landing - 0.02 * air,
  };
}

/** How long his calling for you runs before it repeats. */
export const CALL_SECONDS = 14.2;
/** When he hops for you, and how keenly. Uneven, so it never feels timed. */
const CALLS = [
  { start: 0.4, force: 1 },
  { start: 0.86, force: 0.55 },
  { start: 4.3, force: 0.6 },
  { start: 6.5, force: 0.95 },
  { start: 6.94, force: 0.7 },
  { start: 7.34, force: 0.4 },
  { start: 11.3, force: 0.75 },
];

const callsAt = (time: number, lead: number, length: number) =>
  CALLS.reduce((sum, { start, force }) => sum + force * swell(time, start - lead, length), 0);

/** How far his glow flares up, from 0 to about 1. It rises with each hop and dies away after. */
export const callFlare = (seconds: number) =>
  Math.min(1, callsAt(seconds % CALL_SECONDS, 0.35, 1.9) * 0.8);

/** Dingus wanting you: hops now and then, brows up, cocking his head one way and the other. */
export function callPose(seconds: number): IdlePose {
  const time = seconds % CALL_SECONDS;
  const wave = (count: number, phase = 0) => Math.sin((TAU * count * time) / CALL_SECONDS + phase);
  const hop = callsAt(time, 0, 0.42);
  const cock =
    swell(time, 1.2, 2.9) -
    0.8 * swell(time, 4.6, 1.9) +
    0.6 * swell(time, 8, 3.1) -
    swell(time, 11.6, 2.4);
  const drift = 0.6 * wave(3) + 0.4 * wave(5, 1.3);

  return {
    leftBrowLift: 0.045 + 0.03 * hop + 0.014 * cock + 0.008 * drift,
    leftBrowTilt: 0.1 + 0.07 * cock,
    rightBrowLift: 0.045 + 0.03 * hop - 0.014 * cock + 0.008 * drift,
    rightBrowTilt: -0.1 + 0.07 * cock,
    noseLift: 0.02 * hop + 0.006 * drift,
    noseShift: 0.01 * cock,
    noseSquash: 0.012 * drift,
    mouthLift: 0.012 + 0.025 * hop + 0.006 * drift,
    mouthShift: 0.012 * cock,
    leftCurl: 0.05 + 0.06 * hop + 0.02 * wave(4, 0.4),
    rightCurl: 0.05 + 0.06 * hop + 0.02 * wave(5, 2),
    blink: Math.max(swell(time, 3.2, 0.22), swell(time, 9.2, 0.22), swell(time, 9.55, 0.2)),
    hop: 0.13 * hop,
    lean: 0.09 * cock + 0.012 * drift,
    squash: -0.03 * hop,
  };
}

/** A pose `amount` of the way from one to another. */
export function blendPose(from: IdlePose, to: IdlePose, amount: number): IdlePose {
  const mix = (key: keyof IdlePose) => from[key] * (1 - amount) + to[key] * amount;
  return {
    leftBrowLift: mix("leftBrowLift"),
    leftBrowTilt: mix("leftBrowTilt"),
    rightBrowLift: mix("rightBrowLift"),
    rightBrowTilt: mix("rightBrowTilt"),
    noseLift: mix("noseLift"),
    noseShift: mix("noseShift"),
    noseSquash: mix("noseSquash"),
    mouthLift: mix("mouthLift"),
    mouthShift: mix("mouthShift"),
    leftCurl: mix("leftCurl"),
    rightCurl: mix("rightCurl"),
    blink: mix("blink"),
    hop: mix("hop"),
    lean: mix("lean"),
    squash: mix("squash"),
  };
}
