/**
 * A skin's picture: a still of it at rest, shown while it loads and wherever it
 * can't draw. Taken in the skin's worker, from its canvas, just after a frame.
 */

/** How many pixels across a picture is. It covers the whole canvas, glow room included. */
const PICTURE_PIXELS = 256;
/** Below this share of visible pixels, nothing was really drawn. */
const DRAWN_SHARE = 0.005;
/** Alpha at or below this counts as transparent. */
const FAINT = 8;

/** Whether RGBA `data` shows next to nothing. */
export function isBlank(data: Uint8ClampedArray): boolean {
  const pixels = data.length / 4;
  let shown = 0;
  for (let alpha = 3; alpha < data.length; alpha += 4) {
    if ((data[alpha] ?? 0) > FAINT) shown += 1;
  }
  return shown < pixels * DRAWN_SHARE;
}

/** Base64 of `bytes`, in chunks so a large picture doesn't overflow the call stack. */
export function toBase64(bytes: Uint8Array): string {
  const CHUNK = 0x8000;
  let binary = "";
  for (let start = 0; start < bytes.length; start += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(start, start + CHUNK));
  }
  return btoa(binary);
}

/**
 * A PNG of what `canvas` shows now, and whether it's blank. Call it in the same
 * task as the frame was drawn, before WebGL clears its buffer.
 */
export async function capturePicture(
  canvas: OffscreenCanvas,
): Promise<{ dataUrl: string; blank: boolean }> {
  const picture = new OffscreenCanvas(PICTURE_PIXELS, PICTURE_PIXELS);
  const context = picture.getContext("2d");
  if (context === null) throw new Error("Couldn't take the skin's picture.");
  // A canvas the skin never drew on can't be copied; it's simply blank.
  const still = await createImageBitmap(canvas).catch(() => null);
  if (still !== null) {
    context.drawImage(still, 0, 0, PICTURE_PIXELS, PICTURE_PIXELS);
    still.close();
  }
  const blank = isBlank(context.getImageData(0, 0, PICTURE_PIXELS, PICTURE_PIXELS).data);
  const png = await picture.convertToBlob({ type: "image/png" });
  const bytes = new Uint8Array(await png.arrayBuffer());
  return { dataUrl: `data:image/png;base64,${toBase64(bytes)}`, blank };
}
