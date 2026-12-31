/**
 * Reads a `*.dingus-skin.json` file enough to try its skin out before it's
 * imported. The core reads it again when it's imported (`import_dingus_skin` in
 * `crates/core/src/dingus_skins.rs`). This makes the same checks of the file
 * itself, in the same order and words: its size, its fields, its format, then
 * its version. So a file the core would refuse for what it is never gets a
 * tryout. What's in the fields (the module, the picture, the name's length) is
 * checked by the tryout, and by the core after it.
 */
import { MAX_SOURCE_BYTES } from "./source";

const FILE_FORMAT = "mergetray-dingus-skin";
const FILE_VERSION = 1;

/** The core's `MAX_FILE_BYTES`: a skin at its limits, escaped as JSON, and room round it. */
const MAX_PICTURE_BYTES = 512 * 1024;
const MAX_NAME_CHARS = 24;
const MAX_DESCRIPTION_CHARS = 10_000;
export const MAX_FILE_BYTES =
  MAX_SOURCE_BYTES * 2 +
  MAX_PICTURE_BYTES +
  (MAX_NAME_CHARS + MAX_DESCRIPTION_CHARS) * 6 +
  64 * 1024;

const TOO_LARGE = "That file is too large to be a skin.";
const NOT_A_SKIN = "That file isn't a Dingus skin.";
const NEWER = "That skin was made by a newer MergeTray. Update MergeTray to use it.";

export function readSkinFile(contents: string): { source: string } {
  if (new TextEncoder().encode(contents).length > MAX_FILE_BYTES) throw new Error(TOO_LARGE);
  let file: unknown;
  try {
    file = JSON.parse(contents);
  } catch {
    throw new Error(NOT_A_SKIN);
  }
  if (typeof file !== "object" || file === null || Array.isArray(file)) {
    throw new Error(NOT_A_SKIN);
  }
  const field = (name: string): unknown => Reflect.get(file, name);
  const text = (name: string) => typeof field(name) === "string";
  const version = field("version");
  // The fields the core reads the file into; a description may be left out.
  const fits =
    text("format") &&
    typeof version === "number" &&
    Number.isInteger(version) &&
    version >= 0 &&
    text("name") &&
    (field("description") === undefined || text("description")) &&
    text("source") &&
    text("picture");
  if (!fits || field("format") !== FILE_FORMAT) throw new Error(NOT_A_SKIN);
  if (version !== FILE_VERSION) throw new Error(NEWER);
  const source = field("source");
  if (typeof source !== "string") throw new Error(NOT_A_SKIN);
  return { source };
}
