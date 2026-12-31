import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

export function formatReleaseDate(iso) {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  return new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  }).format(date);
}

function versionHeading(version, isoDate) {
  const date = formatReleaseDate(isoDate);
  return date ? `## Version ${version} · ${date}` : `## Version ${version}`;
}

export function undatedVersions(notes) {
  if (typeof notes !== "string") return [];
  return [...notes.matchAll(/^## Version (\S+)[ \t]*$/gm)].map(
    (match) => match[1],
  );
}

function backfillReleaseDates(notes, releaseDates) {
  if (!releaseDates.size) return notes;
  return notes.replace(/^## Version (\S+)[ \t]*$/gm, (_heading, version) =>
    versionHeading(version, releaseDates.get(version)),
  );
}

// Only these known files from a promoted (or legacy) main release reach the public site.
export async function publishUpdate(
  artifact,
  output,
  target,
  previous = null,
  notes = null,
  releaseDates = null,
) {
  const release = JSON.parse(
    await readFile(join(artifact, "release.json"), "utf8"),
  );
  const expectedVersion =
    target.version ??
    (Number.isInteger(target.run_number) ? `0.3.${target.run_number}` : null);
  const expectedCommit = target.commit ?? target.head_sha ?? null;
  if (
    !expectedVersion ||
    !expectedCommit ||
    release.version !== expectedVersion ||
    release.commit !== expectedCommit ||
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
  const datesByVersion = new Map(releaseDates ?? []);
  if (
    previous?.version &&
    previous.pub_date &&
    !datesByVersion.has(previous.version)
  ) {
    datesByVersion.set(previous.version, previous.pub_date);
  }
  if (target.updated_at) {
    datesByVersion.set(release.version, target.updated_at);
  }
  await writeFile(
    join(output, "latest.json"),
    JSON.stringify(
      {
        version: release.version,
        notes:
          previous?.version === release.version
            ? backfillReleaseDates(previous.notes, datesByVersion)
            : [
                `${versionHeading(release.version, target.updated_at)}\n\n${notes ?? release.notes}`,
                previous &&
                  (previous.notes.startsWith("## Version ")
                    ? backfillReleaseDates(previous.notes, datesByVersion)
                    : `${versionHeading(previous.version, previous.pub_date)}\n\n${previous.notes}`),
              ]
                .filter(Boolean)
                .join("\n\n"),
        pub_date: target.updated_at,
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
