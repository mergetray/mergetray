#!/usr/bin/env node
// Writes MergeTray's notification chime: two soft bell notes, synthesized here
// so the app ships a sound of its own. macOS looks up a notification's named
// sound in the app bundle, not in /System/Library/Sounds.
//
//   node scripts/generate-notification-sound.mjs
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const RATE = 44100;
const SECONDS = 0.9;
const OUT = fileURLToPath(new URL("../apps/desktop/src-tauri/sounds/mergetray-chime.wav", import.meta.url));

// [start (s), fundamental (Hz), loudness]
const NOTES = [
  [0, 1318.51, 0.55], // E6
  [0.11, 1975.53, 0.45], // B6
];
// Bell-like partials: [frequency ratio, loudness, decay rate (1/s)]
const PARTIALS = [
  [1, 1, 6],
  [2.01, 0.25, 10],
  [3.02, 0.08, 16],
];

const frames = Math.round(RATE * SECONDS);
const samples = new Float64Array(frames);
for (const [start, frequency, loudness] of NOTES) {
  const first = Math.round(start * RATE);
  for (let i = first; i < frames; i += 1) {
    const t = (i - first) / RATE;
    const attack = Math.min(1, t / 0.004);
    let value = 0;
    for (const [ratio, partialLoudness, decay] of PARTIALS) {
      value += partialLoudness * Math.exp(-decay * t) * Math.sin(2 * Math.PI * frequency * ratio * t);
    }
    samples[i] = (samples[i] ?? 0) + loudness * attack * value;
  }
}
// Fade the tail to silence so it never clicks.
const fade = Math.round(RATE * 0.05);
for (let i = 0; i < fade; i += 1) {
  const index = frames - 1 - i;
  samples[index] = (samples[index] ?? 0) * (i / fade);
}

const peak = samples.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
const gain = 0.7 / peak;
const data = Buffer.alloc(frames * 2);
samples.forEach((value, i) => {
  data.writeInt16LE(Math.round(value * gain * 32767), i * 2);
});

const header = Buffer.alloc(44);
header.write("RIFF", 0);
header.writeUInt32LE(36 + data.length, 4);
header.write("WAVE", 8);
header.write("fmt ", 12);
header.writeUInt32LE(16, 16); // fmt chunk size
header.writeUInt16LE(1, 20); // PCM
header.writeUInt16LE(1, 22); // mono
header.writeUInt32LE(RATE, 24);
header.writeUInt32LE(RATE * 2, 28); // byte rate
header.writeUInt16LE(2, 32); // block align
header.writeUInt16LE(16, 34); // bits per sample
header.write("data", 36);
header.writeUInt32LE(data.length, 40);

writeFileSync(OUT, Buffer.concat([header, data]));
console.log(`wrote ${OUT}`);
