import { expect, it } from "vitest";
import { updateNotesSince } from "./updateNotes";

const notes = (...versions: string[]) =>
  versions.map((version) => `## Version ${version}\n\n- ${version}`).join("\n\n");

it("keeps the notes for every version after the installed one", () => {
  expect(updateNotesSince(notes("0.3.10", "0.3.9", "0.3.8"), "0.3.8")).toBe(
    notes("0.3.10", "0.3.9"),
  );
});

it("treats a preview as older than its release and newer than the one before", () => {
  const release = notes("0.3.10", "0.3.9");
  expect(updateNotesSince(release, "0.3.10-preview.4")).toBe(notes("0.3.10"));
  expect(updateNotesSince(notes("0.3.10-preview.4"), "0.3.9")).toBe(notes("0.3.10-preview.4"));
  expect(updateNotesSince(notes("0.3.10-preview.10"), "0.3.10-preview.9")).toBe(
    notes("0.3.10-preview.10"),
  );
  expect(updateNotesSince(notes("0.3.10-preview.4"), "0.3.10")).toBe("");
});
