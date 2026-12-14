import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

// Only these known files from a successful main build reach the public site.
export async function publishUpdate(
  artifact,
  output,
  run,
  previous = null,
  notes = null,
) {
  const release = JSON.parse(
    await readFile(join(artifact, "release.json"), "utf8"),
  );
  if (
    release.version !== `0.3.${run.run_number}` ||
    release.commit !== run.head_sha ||
    !/^[a-f0-9]{40}$/.test(release.commit)
  ) {
    throw new Error(
      "Update build identity does not match its successful workflow run.",
    );
  }
  const signature = (
    await readFile(join(artifact, "MergeTray.app.tar.gz.sig"), "utf8")
  ).trim();
  if (!signature) throw new Error("Update signature is empty.");
  const destination = join(output, release.commit);
  await mkdir(destination, { recursive: true });
  await cp(
    join(artifact, "MergeTray.app.tar.gz"),
    join(destination, "MergeTray.app.tar.gz"),
  );
  await writeFile(
    join(output, "latest.json"),
    JSON.stringify(
      {
        version: release.version,
        notes:
          previous?.version === release.version
            ? previous.notes
            : [
                `## Version ${release.version}\n\n${notes ?? release.notes}`,
                previous &&
                  (previous.notes.startsWith("## Version ")
                    ? previous.notes
                    : `## Version ${previous.version}\n\n${previous.notes}`),
              ]
                .filter(Boolean)
                .join("\n\n"),
        pub_date: run.updated_at,
        platforms: {
          "darwin-aarch64": {
            signature,
            url: `https://mergetray.com/updates/${release.commit}/MergeTray.app.tar.gz`,
          },
        },
      },
      null,
      2,
    ) + "\n",
  );
}
