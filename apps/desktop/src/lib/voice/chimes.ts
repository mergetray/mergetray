/**
 * Voice's chimes. The mic's two are the same two soft notes, going up as it comes on and
 * down as it goes off; "got it" is two quick, quieter ticks in the same key, once what they
 * said is heard and on its way to him. They play through their own audio context, kept for
 * the window's lifetime, so "off" still plays after the conversation has closed his voice.
 */

export type Chime = "on" | "off" | "gotIt";

/** Their level next to his voice; the mic's files peak near full scale. */
const VOLUME = 0.5;
/** Fetched from the app's own origin, so its CSP needs 'self' in `connect-src`. */
export const CHIME_FILES: Record<Chime, string> = {
  on: "/sfx/mic-on.m4a",
  off: "/sfx/mic-off.m4a",
  gotIt: "/sfx/got-it.m4a",
};

let context: AudioContext | null = null;
const sounds = new Map<Chime, Promise<AudioBuffer>>();

function audio(): AudioContext {
  context ??= new AudioContext();
  return context;
}

function load(chime: Chime): Promise<AudioBuffer> {
  const loaded = sounds.get(chime);
  if (loaded !== undefined) return loaded;
  const loading = fetch(CHIME_FILES[chime])
    .then((response) => {
      if (!response.ok) throw new Error(`${CHIME_FILES[chime]}: ${String(response.status)}`);
      return response.arrayBuffer();
    })
    .then((data) => audio().decodeAudioData(data));
  // Try again next time rather than keep a failure.
  loading.catch(() => sounds.delete(chime));
  sounds.set(chime, loading);
  return loading;
}

/** Voice works without chimes, but a failure is logged rather than hidden. */
function skipped(what: string): (error: unknown) => void {
  return (error) => {
    console.warn(`Chime ${what} skipped (audio ${context?.state ?? "not started"}):`, error);
  };
}

/**
 * Wakes chime audio and loads every chime. Call it from the click: WebKit only lets
 * audio start from one, and a context woken then can play later on its own.
 */
export function primeChimes(): void {
  const chimes = audio();
  if (chimes.state !== "running") void chimes.resume().catch(skipped("resume"));
  for (const chime of ["on", "off", "gotIt"] as const) void load(chime).catch(skipped(chime));
}

/**
 * Plays a chime once, resolving when it has finished playing. A chime that can't play
 * is skipped, resolving at once; voice works without it.
 */
export async function playChime(chime: Chime): Promise<void> {
  const chimes = audio();
  try {
    // Opening the mic can interrupt audio in WebKit.
    if (chimes.state !== "running") await chimes.resume();
    const buffer = await load(chime);
    const source = chimes.createBufferSource();
    source.buffer = buffer;
    const gain = chimes.createGain();
    gain.gain.value = VOLUME;
    source.connect(gain);
    gain.connect(chimes.destination);
    const ended = new Promise<void>((resolve) => {
      source.onended = () => {
        resolve();
      };
    });
    source.start();
    await ended;
  } catch (error) {
    skipped(chime)(error);
  }
}
