/**
 * The context doc's versions and agents' proposals for the browser mock. The
 * core is the source of truth (`crates/core/src/context.rs`); this keeps the
 * same shapes so the Context tab's review bar and History can be clicked
 * through. It only knows the stream's own doc's top-level sections.
 */
import type { ContextProposal } from "../bindings/ContextProposal";
import type { ContextState } from "../bindings/ContextState";
import type { ContextVersion } from "../bindings/ContextVersion";
import type { SessionId } from "../bindings/SessionId";
import type { Stream } from "../bindings/Stream";
import type { StreamId } from "../bindings/StreamId";
import type { FailWith } from "./backend";

const HEADING = /^ {0,3}#{1,6}\s+(.*?)\s*#*\s*$/;

/** The doc cut at its headings: the text before the first, then each section, by lowercased name. */
function parts(doc: string): [string, string][] {
  const out: [string, string[]][] = [["", []]];
  for (const line of doc.split("\n")) {
    const heading = HEADING.exec(line);
    if (heading) out.push([(heading[1] ?? "").toLowerCase(), []]);
    out.at(-1)?.[1].push(line);
  }
  return out.map(([key, lines]) => [key, lines.join("\n").trim()]);
}

const bodyOf = (part: string) => part.split("\n").slice(1).join("\n").trim();

function changedSections(before: string, after: string): string[] {
  const [was, now] = [new Map(parts(before)), new Map(parts(after))];
  const names: string[] = [];
  for (const [key, text] of [...now, ...was]) {
    if (key === "" || was.get(key) === now.get(key)) continue;
    const name = HEADING.exec(text.split("\n")[0] ?? "")?.[1] ?? key;
    if (!names.includes(name)) names.push(name);
  }
  return names;
}

function withSection(doc: string, name: string, body: string): string {
  const list = parts(doc);
  const at = list.findIndex(([key]) => key === name.toLowerCase());
  const section = `## ${name}\n\n${body.trim()}`;
  if (at === -1) list.push([name.toLowerCase(), section]);
  else {
    const head = list[at]?.[1].split("\n")[0] ?? `## ${name}`;
    list[at] = [name.toLowerCase(), `${head}\n\n${body.trim()}`];
  }
  return list
    .map(([, text]) => text)
    .filter((text) => text !== "")
    .join("\n\n");
}

export function mockContext(fail: FailWith) {
  const versions = new Map<StreamId, ContextVersion[]>();
  const proposals: ContextProposal[] = [];
  const revisionOf = (id: StreamId) => versions.get(id)?.length ?? 0;

  const write = (
    stream: Stream,
    markdown: string,
    now: number,
    author: Partial<ContextVersion> & Pick<ContextVersion, "action">,
  ) => {
    const text = markdown.trim();
    if (text === stream.intent && author.restoredFrom == null) return revisionOf(stream.id);
    const list = versions.get(stream.id) ?? [];
    list.push({
      revision: list.length + 1,
      markdown: text,
      actor: "human",
      sessionId: null,
      review: null,
      proposalId: null,
      sections: changedSections(stream.intent, text),
      reason: "",
      restoredFrom: null,
      createdAt: now,
      ...author,
    });
    versions.set(stream.id, list);
    stream.intent = text;
    stream.updatedAt = now;
    return list.length;
  };

  const checkBase = (stream: Stream, base: number) => {
    const current = revisionOf(stream.id);
    if (base !== current)
      fail({
        kind: "conflict",
        message: `The context changed while you were editing (now version ${String(current)}). Your text is kept; review the newer version and save again.`,
      });
  };

  return {
    state: (id: StreamId): ContextState => ({
      revision: revisionOf(id),
      proposals: proposals.filter((p) => p.streamId === id && p.status === "pending"),
    }),
    history: (id: StreamId): ContextVersion[] => [...(versions.get(id) ?? [])].reverse(),
    /** A new stream's starting text, as its first version. */
    created(stream: Stream, now: number) {
      const text = stream.intent;
      stream.intent = "";
      write(stream, text, now, { action: "create_stream" });
    },
    /** `edit_stream`'s intent: written without a base. */
    replaced: (stream: Stream, markdown: string, now: number) =>
      write(stream, markdown, now, { action: "edit_stream" }),
    edit(stream: Stream, base: number, markdown: string, reason: string, now: number) {
      checkBase(stream, base);
      return write(stream, markdown, now, { action: "edit_context", reason: reason.trim() });
    },
    /** An agent's edit to a section, applied at once and left for a person to review; for seeding. */
    agentEdit(
      stream: Stream,
      sessionId: SessionId,
      section: string,
      after: string,
      reason: string,
      now: number,
    ) {
      const current = parts(stream.intent).find(([key]) => key === section.toLowerCase());
      const id = crypto.randomUUID();
      const baseRevision = revisionOf(stream.id);
      const revision = write(stream, withSection(stream.intent, section, after), now, {
        action: "agent_edit_context",
        actor: "agent",
        sessionId,
        review: "pending",
        proposalId: id,
        reason,
      });
      proposals.push({
        id,
        streamId: stream.id,
        sessionId,
        doc: null,
        section,
        before: current === undefined ? null : bodyOf(current[1]),
        after,
        reason,
        baseRevision,
        revision,
        batch: `${sessionId}:mock-turn`,
        status: "pending",
        createdAt: now,
      });
    },
    /** Accept leaves the text as it is; undo puts back what each edit replaced, newest first, as one version. */
    decide(stream: Stream, ids: readonly string[], accept: boolean, now: number) {
      if (ids.length === 0) fail({ kind: "invalid", message: "Choose an edit." });
      const edits: ContextProposal[] = [];
      for (const id of ids) {
        const proposal = proposals.find((p) => p.id === id && p.streamId === stream.id);
        if (proposal === undefined)
          return fail({ kind: "not_found", message: `context edit ${id} does not exist` });
        if (proposal.status !== "pending")
          fail({
            kind: "invalid",
            message: `The edit to ${proposal.section ?? "the doc"} was already ${proposal.status === "accepted" ? "accepted" : "undone"}.`,
          });
        edits.push(proposal);
      }
      edits.sort((a, b) => b.revision - a.revision);
      const sections = [...new Set(edits.map((edit) => edit.section ?? "the doc"))];
      if (!accept) {
        let text = stream.intent;
        for (const edit of edits) {
          const name = edit.section ?? "the doc";
          const current = parts(text).find(([key]) => key === name.toLowerCase());
          if (current === undefined || bodyOf(current[1]) !== edit.after)
            fail({
              kind: "invalid",
              message: `${name} changed after the AI edit, so Undo would lose that change. Edit it by hand, or accept.`,
            });
          text =
            edit.before === null
              ? parts(text)
                  .filter(([key]) => key !== name.toLowerCase())
                  .map(([, part]) => part)
                  .filter((part) => part !== "")
                  .join("\n\n")
              : withSection(text, name, edit.before);
        }
        write(stream, text, now, {
          action: "undo_context_edits",
          reason: `Undid AI edits to ${sections.join(", ")}`,
        });
      }
      for (const edit of edits) edit.status = accept ? "accepted" : "rejected";
      for (const version of versions.get(stream.id) ?? [])
        if (edits.some((edit) => edit.id === version.proposalId))
          version.review = accept ? "accepted" : "rejected";
      return { revision: revisionOf(stream.id), sections };
    },
    restore(stream: Stream, revision: number, base: number, now: number) {
      checkBase(stream, base);
      const version = versions.get(stream.id)?.find((v) => v.revision === revision);
      if (version === undefined)
        return fail({ kind: "invalid", message: `There's no version ${String(revision)}.` });
      return write(stream, version.markdown, now, {
        action: "restore_context_version",
        reason: `Restored version ${String(revision)}`,
        restoredFrom: revision,
      });
    },
  };
}
