/** Audio as Dingus's voice moves it: mono 16-bit little-endian PCM, in base64. */

/** What the core hears: live transcription takes 24 kHz. */
export const LISTEN_SAMPLE_RATE = 24_000;
/** What the core's speech arrives at. */
export const SPEECH_SAMPLE_RATE = 24_000;

/** Float samples (-1…1) as 16-bit little-endian PCM, base64. */
export function encodePcm(samples: Float32Array): string {
  const bytes = new Uint8Array(samples.length * 2);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < samples.length; i++) {
    const clamped = Math.max(-1, Math.min(1, samples[i] ?? 0));
    view.setInt16(i * 2, Math.round(clamped * 0x7fff), true);
  }
  let binary = "";
  // Small enough to pass as arguments.
  const chunk = 0x2000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** 16-bit little-endian PCM in base64 as float samples (-1…1). */
export function decodePcm(base64: string): Float32Array<ArrayBuffer> {
  const binary = atob(base64);
  const count = Math.floor(binary.length / 2);
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const low = binary.charCodeAt(i * 2);
    const high = binary.charCodeAt(i * 2 + 1);
    const value = (high << 8) | low;
    samples[i] = (value >= 0x8000 ? value - 0x10000 : value) / 0x8000;
  }
  return samples;
}

/** Joins recorded chunks into one buffer. */
export function joinSamples(chunks: readonly Float32Array[]): Float32Array<ArrayBuffer> {
  const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const out = new Float32Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}
