import { saveDelay } from "../lib/contextSave";
import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import { useMutation } from "@tanstack/react-query";
import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useStreamDeviceContext } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
import type { ContextProposal } from "../bindings/ContextProposal";
import type { ContextProposalId } from "../bindings/ContextProposalId";
import type { ContextThread } from "../bindings/ContextThread";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { createBlockEditor, type BlockEditor, type ImageStore } from "../lib/blockEditor";
import { clearQuotes, paintQuotes, quoteRanges, threadAt } from "../lib/commentHighlights";
import { fromMarkdown, isBlank } from "../lib/contextDoc";
import { createDrafts } from "../lib/contextDrafts";
import { keepUntouched, mergeContext } from "../lib/contextMerge";
import { editsInView, seenEdits, type SeenEdits } from "../lib/contextSeen";
import { arranged, docShowing, docText, withDoc } from "../lib/issueSections";
import { sourceFacts, type SourceFacts } from "../lib/sources";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { ContextComments, type ActiveThread, type QuoteDraft } from "./ContextComments";
import { ContextHistory } from "./ContextHistory";
import { ErrorNotice } from "./ErrorNotice";
import { CloseIcon, IssueBarIcon } from "./Icons";
import { StreamParent } from "./StreamParent";
import { SubStreams } from "./SubStreams";
import { windowOf } from "../lib/realms";
import { fileDropOn } from "../lib/fileDropTarget";
import { Notice } from "./Notice";

/** How long an agent's edit stays highlighted on screen before it counts as seen and fades. */
const SEEN_AFTER_MS = 1000;

/** Context not yet saved, kept here so it outlives the editor. */
const drafts = createDrafts();

/** What the issue bar drives in the doc. */
interface DocControls {
  /** Show an issue's doc, with `body` written in after what it already holds. */
  openIssue: ((key: string, body: string) => Promise<void>) | null;
  /** Keep an unlinking issue's doc, in the first remaining issue's or the stream's own. */
  dropIssue: ((key: string) => void) | null;
  /** Save what's typed now, without waiting for typing to pause. */
  flush: (() => void) | null;
  /** Save what's typed now, and settle once the saves running have, so a comment checks the doc as shown. */
  saved: (() => Promise<void>) | null;
  /** Save what's typed now and reject if any context draft still hasn't persisted. */
  persist: (() => Promise<void>) | null;
}

/** An issue's body as the doc: its markdown, without the template comments issue forms leave. */
function issueDoc(body: string): string {
  return body.replace(/<!--[\s\S]*?-->/g, "").trim();
}

/**
 * The stream's context doc: the issues it resolves, its title and parent, a
 * block editor, and its sub-streams. Each linked issue has its own doc; selecting an issue shows its
 * doc. The docs save together as markdown in the stream's intent, which
 * agents read. Agents' edits land in the doc, highlighted until you've seen them, and History
 * shows every saved version.
 */
export function ContextDoc({
  detail,
  onSelectStream,
  onOpenSession,
}: {
  detail: StreamDetail;
  onSelectStream: (id: StreamId) => void;
  onOpenSession: (id: SessionId) => void;
}) {
  const { stream } = detail.summary;
  const [showHistory, setShowHistory] = useState(false);
  const [moving, setMoving] = useState(false);
  // Text chosen in the doc to comment on, and the thread in focus.
  const [draft, setDraft] = useState<QuoteDraft | null>(null);
  const [active, setActive] = useState<ActiveThread | null>(null);
  const controls = useRef<DocControls>({
    openIssue: null,
    dropIssue: null,
    flush: null,
    saved: null,
    persist: null,
  });
  // The editor registers what the issue bar can drive.
  const register = useCallback((part: Partial<DocControls>) => {
    Object.assign(controls.current, part);
  }, []);
  const doc = useCallback(() => controls.current, []);
  const keys = detail.links.map((item) => sourceFacts(item.source).reference);
  const [chosen, setChosen] = useState<string | null>(null);
  const selected = chosen !== null && keys.includes(chosen) ? chosen : (keys[0] ?? null);
  const versions = detail.context.revision;
  return (
    <div className="ctx-doc" id="section-intent">
      {!showHistory && (
        <IssueBar detail={detail} doc={doc} selected={selected} onSelect={setChosen} />
      )}
      <DocTitle streamId={stream.id} title={stream.title} disabled={moving} />
      <div className="ctx-head">
        <StreamParent
          detail={detail}
          onSelectStream={onSelectStream}
          onMovingChange={setMoving}
          beforeMoveMachine={async () => {
            const persist = doc().persist;
            if (persist !== null) {
              await persist();
            } else if (drafts.held(stream.id) !== null) {
              throw new Error("Context edits haven't been saved yet.");
            }
          }}
        />
        {versions > 0 && (
          <div className="ctx-toolbar">
            <Button
              variant="ghost"
              size="compact"
              onClick={() => {
                doc().flush?.();
                setShowHistory(!showHistory);
              }}
            >
              {showHistory ? "Back to the doc" : `History · v${String(versions)}`}
            </Button>
          </div>
        )}
      </div>
      {showHistory ? (
        <ContextHistory detail={detail} onOpenSession={onOpenSession} />
      ) : (
        <>
          <div inert={moving}>
            <DocEditor
              streamId={stream.id}
              intent={stream.intent}
              revision={detail.context.revision}
              proposals={detail.context.proposals}
              keys={keys}
              selected={selected}
              register={register}
              threads={detail.contextThreads}
              active={active}
              onActivate={setActive}
              onComment={setDraft}
            />
          </div>
          <ContextComments
            detail={detail}
            beforeComment={async () => {
              await doc().saved?.();
            }}
            draft={draft}
            onClearDraft={() => {
              setDraft(null);
            }}
            active={active}
            onActivate={setActive}
            onOpenSession={onOpenSession}
          />
          <SubStreams detail={detail} onSelectStream={onSelectStream} />
        </>
      )}
    </div>
  );
}

/** The core's name for a stream nobody has named; the title field shows it as its placeholder. */
const UNTITLED = "Untitled stream";

/** The stream's title at the top of its doc, edited in place like the header's. */
function DocTitle({
  streamId,
  title,
  disabled = false,
}: {
  streamId: StreamId;
  title: string;
  disabled?: boolean;
}) {
  const dispatch = useDispatch();
  const shown = title === UNTITLED ? "" : title;
  const [draft, setDraft] = useState(shown);
  const editing = useRef(false);
  // The title when this edit began, for Escape to put back, and the last one
  // this edit saved, which `title` may not show yet.
  const original = useRef(shown);
  const sent = useRef<string | null>(null);
  const send = (next: string) => {
    sent.current = next;
    dispatch.mutate(
      // By name, since a stream without a repository can't have a blank title.
      { type: "edit_stream", streamId, title: next === "" ? UNTITLED : next, intent: null },
      {
        onError: () => {
          sent.current = null;
        },
      },
    );
  };
  const input = useRef<HTMLTextAreaElement>(null);
  // The title wraps: the field grows to fit its lines, at any width.
  useLayoutEffect(() => {
    const field = input.current;
    if (!field) return;
    const fit = () => {
      field.style.height = "auto";
      field.style.height = `${String(field.scrollHeight)}px`;
    };
    fit();
    const observer = new (windowOf(field).ResizeObserver)(fit);
    observer.observe(field);
    return () => {
      observer.disconnect();
    };
  }, [draft]);
  useEffect(() => {
    if (!editing.current) setDraft(shown);
  }, [shown]);
  // Escape discards the edit; the blur it causes mustn't save it.
  const discarding = useRef(false);
  const save = () => {
    editing.current = false;
    // Clearing the title leaves the stream untitled, as it started.
    const next = discarding.current ? original.current : draft.trim();
    discarding.current = false;
    setDraft(next);
    if (next !== (sent.current ?? shown)) send(next);
  };
  return (
    <>
      <TextArea
        inputRef={input}
        className="doc-title"
        variant="ghost"
        label="Title"
        placeholder={UNTITLED}
        autoComplete="off"
        rows={1}
        disabled={disabled}
        value={draft}
        onFocus={() => {
          editing.current = true;
          original.current = shown;
          sent.current = null;
        }}
        onChange={(value) => {
          // A title is one line of text, even when it wraps; pasted line breaks become spaces.
          const next = value.replace(/\s*\n\s*/g, " ");
          // Gaining its first text or losing its last changes what the stream
          // offers next, so that saves without waiting to leave the field.
          if (saveDelay(draft, next) === 0) send(next.trim());
          setDraft(next);
        }}
        onBlur={save}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            event.currentTarget.blur();
          }
          if (event.key === "Escape") {
            discarding.current = true;
            event.currentTarget.blur();
          }
        }}
      />
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}

/**
 * The issues this stream resolves, and a field to link another. Each linked
 * issue has its own doc; selecting its bar shows it. Linking an issue writes
 * its body in after its doc (the first issue's holds the stream's own);
 * unlinking keeps what its doc holds. The stream's first issue also names the stream.
 */
function IssueBar({
  detail,
  doc,
  selected,
  onSelect,
}: {
  detail: StreamDetail;
  doc: () => DocControls;
  selected: string | null;
  onSelect: (key: string) => void;
}) {
  const { stream } = detail.summary;
  const deviceId = useStreamDeviceContext();
  const [reference, setReference] = useState("");
  const [adding, setAdding] = useState(false);
  // While linking: what the bar is reading, then the link that just landed.
  const [reading, setReading] = useState<{ reference: string; facts: SourceFacts | null } | null>(
    null,
  );
  const [landed, setLanded] = useState<string | null>(null);
  const dispatch = useDispatch();
  const link = useMutation({
    mutationFn: async ({ input, first }: { input: string; first: boolean }) => {
      setReading({ reference: input, facts: null });
      const resolution =
        deviceId === undefined
          ? await backend.resolveSource(input, stream.repositoryId)
          : await backend.resolveSource(input, stream.repositoryId, deviceId);
      if (resolution.linkedStreams.some((s) => s.stream.id === stream.id))
        throw new Error("This stream already links that issue.");
      const facts = sourceFacts(resolution.source);
      setReading({ reference: facts.reference, facts });
      const outcome = await dispatch.mutateAsync({
        type: "link_source",
        streamId: stream.id,
        source: resolution.input,
      });
      setReading(null);
      if (outcome.type === "source_linked") {
        setLanded(outcome.link.id);
        window.setTimeout(() => {
          setLanded(null);
        }, 1400);
      }
      onSelect(facts.reference);
      if (first && facts.title.trim() !== "") {
        dispatch.mutate({
          type: "edit_stream",
          streamId: stream.id,
          title: facts.title.trim(),
          intent: null,
        });
      }
      await doc().openIssue?.(facts.reference, issueDoc(facts.body));
    },
    onSuccess: () => {
      setReference("");
      setAdding(false);
    },
    onError: () => {
      setReading(null);
    },
  });
  const showField = detail.links.length === 0 || adding;
  const several = detail.links.length > 1;
  return (
    <div className="issue-bars" role={several ? "tablist" : undefined} aria-label="Linked issues">
      {detail.links.map((item) => {
        const facts = sourceFacts(item.source);
        const isSelected = facts.reference === selected;
        const select = () => {
          onSelect(facts.reference);
        };
        return (
          <div
            key={item.id}
            className={[
              "issue-bar issue-bar-linked",
              several && !isSelected ? "issue-bar-other" : "",
              landed === item.id ? "ib-landed" : "",
            ].join(" ")}
            {...(several
              ? {
                  role: "tab",
                  tabIndex: 0,
                  "aria-selected": isSelected,
                  title: isSelected ? undefined : `Show ${facts.reference}'s doc`,
                  onClick: (event: React.MouseEvent) => {
                    if (!(event.target instanceof Element && event.target.closest("button")))
                      select();
                  },
                  onKeyDown: (event: React.KeyboardEvent) => {
                    if (event.target !== event.currentTarget) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      select();
                    }
                  },
                }
              : {})}
          >
            <IssueBarIcon />
            <span className="issue-bar-text">
              {isSelected || !several ? "Linked " : ""}
              <span className="issue-bar-name">
                {facts.reference} {facts.title}
              </span>
            </span>
            {facts.state !== "open" && <span className="issue-bar-state">{facts.state}</span>}
            <button
              type="button"
              className="issue-bar-button issue-bar-ghost"
              title={`Open on ${facts.tracker}`}
              onClick={() => {
                void backend.openUrl(facts.url);
              }}
            >
              Open
            </button>
            <button
              type="button"
              className="issue-bar-button issue-bar-ghost"
              disabled={dispatch.isPending}
              onClick={() => {
                doc().dropIssue?.(facts.reference);
                dispatch.mutate({ type: "unlink_source", streamId: stream.id, linkId: item.id });
              }}
            >
              Unlink
            </button>
          </div>
        );
      })}
      {reading ? (
        <div className="issue-bar ib-reading" aria-busy="true" role="status">
          <span className="ib-orb" aria-hidden="true" />
          <span className="ib-read">
            <span className="ib-read-t">
              Reading <b>{reading.reference}</b>
            </span>
            {reading.facts && <span className="ib-read-sub">{reading.facts.title}</span>}
          </span>
          <span className="ib-scan" aria-hidden="true" />
        </div>
      ) : showField ? (
        <form
          className="issue-bar"
          onSubmit={(event) => {
            event.preventDefault();
            if (reference.trim() !== "")
              link.mutate({ input: reference.trim(), first: detail.links.length === 0 });
          }}
        >
          <IssueBarIcon />
          <TextInput
            className="issue-bar-input"
            variant="ghost"
            fill={false}
            label="Link a GitHub issue"
            placeholder={
              // `#123` names an issue in the stream's own GitHub repository.
              stream.repositoryId === null || detail.repository?.repository.repo === null
                ? "Link a GitHub issue — paste a URL or owner/repo#123"
                : "Link a GitHub issue — paste a URL or type #"
            }
            autoComplete="off"
            value={reference}
            autoFocus={adding}
            onChange={(value) => {
              setReference(value);
              link.reset();
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape" && detail.links.length > 0) setAdding(false);
            }}
          />
          <Button
            type="submit"
            variant="outline"
            size="large"
            loading={link.isPending}
            disabled={link.isPending || reference.trim() === ""}
          >
            {link.isPending ? "Linking…" : "Link"}
          </Button>
          {detail.links.length > 0 && (
            <IconButton
              variant="ghost"
              size="large"
              label="Cancel"
              title="Cancel"
              onClick={() => {
                setAdding(false);
                setReference("");
                link.reset();
              }}
            >
              <CloseIcon />
            </IconButton>
          )}
        </form>
      ) : (
        <button
          type="button"
          className="issue-bar-more"
          onClick={() => {
            setAdding(true);
          }}
        >
          + Link another issue
        </button>
      )}
      {link.isError && <ErrorNotice error={apiErrorOf(link.error)} />}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}

/**
 * The block editor on the selected issue's doc, saving the context a moment after typing stops.
 * Agents' edits type themselves in as they land, and stay highlighted until you've seen them:
 * the section each is in has been on screen a moment, or you typed while it was on screen.
 */
function DocEditor({
  streamId,
  intent,
  revision,
  proposals,
  keys,
  selected,
  register,
  threads,
  active,
  onActivate,
  onComment,
}: {
  streamId: StreamId;
  intent: string;
  /** The version `intent` is. */
  revision: number;
  /** Agents' edits not seen yet. */
  proposals: readonly ContextProposal[];
  keys: readonly string[];
  selected: string | null;
  register: (part: Partial<DocControls>) => void;
  /** Comment threads; open inline ones are highlighted where their quote is. */
  threads: readonly ContextThread[];
  active: ActiveThread | null;
  onActivate: (thread: ActiveThread | null) => void;
  /** Start an inline comment on text selected in the doc. */
  onComment: (draft: QuoteDraft) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  // The editor is made once per stream; these reach the latest handlers and focus.
  const handlers = useRef({ onActivate, onComment, active });
  useEffect(() => {
    handlers.current = { onActivate, onComment, active };
  });
  const editor = useRef<BlockEditor | null>(null);
  // What the stream holds, as far as this editor knows: the text and version it loaded or last saved.
  // Saves name that version, so one that started from an older version can't overwrite a newer one.
  const saved = useRef({ text: intent, revision });
  // A newer version changed the same section as the draft: the draft waits for you.
  const [stale, setStale] = useState<{ text: string; revision: number } | null>(null);
  // The doc in the editor (an issue's reference, or null for the stream's own), and the linked issues.
  const editing = useRef(selected);
  const linked = useRef(keys);
  const flushNow = useRef<() => void>(() => undefined);
  const deviceId = useStreamDeviceContext();
  const dispatch = useDispatch();
  const { mutateAsync } = dispatch;
  useEffect(() => {
    linked.current = keys;
  });
  // The newest context: an unacknowledged draft, or else what the stream holds.
  const latest = useCallback(() => drafts.held(streamId) ?? saved.current.text, [streamId]);
  const show = useCallback((text: string) => {
    editor.current?.load(docText(text, editing.current, linked.current));
  }, []);
  const send = useCallback(
    async (typed: string) => {
      // The editor writes the whole doc in its own Markdown; keep the sections you didn't change
      // as they were written, so an agent's edit you didn't touch can still be undone.
      const next = keepUntouched(saved.current.text, typed);
      const save = async (markdown: string, baseRevision: number) => {
        const outcome = await mutateAsync({
          type: "edit_context",
          streamId,
          baseRevision,
          markdown,
          reason: "",
        });
        if (outcome.type === "context_changed")
          saved.current = { text: outcome.stream.intent, revision: outcome.revision };
      };
      try {
        await save(next, saved.current.revision);
      } catch (error) {
        if (apiErrorOf(error).kind !== "conflict") throw error;
        // Someone saved since this editor loaded: keep both when you changed different sections.
        const current =
          deviceId === undefined
            ? await backend.streamDetail(streamId)
            : await backend.streamDetail(streamId, deviceId);
        const theirs = { text: current.summary.stream.intent, revision: current.context.revision };
        const merged = mergeContext(saved.current.text, next, theirs.text);
        if (merged === null) {
          setStale(theirs);
          throw error;
        }
        await save(merged, theirs.revision);
        // The editor shows the other sections that changed, so your next save keeps them.
        if (merged !== next) show(merged);
      }
    },
    [mutateAsync, streamId, deviceId, show],
  );
  // A failure shows through `dispatch`, and the draft stays held.
  const settle = useCallback((attempt: Promise<string | null>) => {
    void attempt.then(
      () => undefined,
      () => undefined,
    );
  }, []);
  const retry = () => {
    settle(drafts.retry(streamId, send));
  };
  // Save the draft over the newer version; that version stays in History.
  const keepMine = () => {
    if (stale === null) return;
    saved.current = stale;
    setStale(null);
    retry();
  };
  // Uploads and drops copy each file into the core, in order; the doc links to the copies.
  // A failure stops there and shows its error; images copied before it stay.
  const [imageError, setImageError] = useState<ApiError | null>(null);
  const keepImages = useCallback(
    async (paths: Promise<readonly string[]>) => {
      setImageError(null);
      const kept: string[] = [];
      try {
        for (const path of await paths) {
          const outcome = await mutateAsync({ type: "add_context_image", streamId, path });
          if (outcome.type === "context_image_added") kept.push(outcome.path);
        }
      } catch (error) {
        setImageError(apiErrorOf(error));
      }
      return kept;
    },
    [mutateAsync, streamId],
  );
  const images = useMemo<ImageStore>(
    () => ({
      upload: () => keepImages(backend.pickImages()),
      show: async (path) => {
        try {
          return deviceId === undefined
            ? await backend.contextImage(streamId, path)
            : await backend.contextImage(streamId, path, deviceId);
        } catch (error) {
          throw new Error(apiErrorOf(error).message, { cause: error });
        }
      },
    }),
    [keepImages, streamId, deviceId],
  );

  // Files dropped on the doc from Finder are added as images where they were dropped.
  // If another doc opened while they were copied, they aren't added; it says so.
  const [dropMissed, setDropMissed] = useState(false);
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | null = null;
    const over = (x: number, y: number) => host.current !== null && fileDropOn(host.current, x, y);
    void backend
      .onFileDrag((event) => {
        const instance = editor.current;
        if (!instance) return;
        if (event.type === "leave" || !over(event.x, event.y)) {
          instance.fileDragLeave();
          return;
        }
        if (event.type === "over") {
          instance.fileDragOver(event.y);
          return;
        }
        if (event.paths.length === 0) return;
        const add = instance.fileDrop(event.y);
        const doc = editing.current;
        setDropMissed(false);
        void keepImages(Promise.resolve(event.paths)).then((kept) => {
          // Another stream's doc may have replaced this one while they were copied.
          if (editor.current !== instance) return;
          // Or another linked issue's doc: the place they were dropped is gone.
          if (editing.current !== doc) setDropMissed(kept.length > 0);
          else add(kept);
        });
      })
      .then((unsubscribe) => {
        if (disposed) unsubscribe();
        else stop = unsubscribe;
      });
    return () => {
      disposed = true;
      stop?.();
    };
  }, [keepImages]);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    let timer: number | undefined;
    let pending: { key: string | null; doc: string } | null = null;
    // The saves started here, settled or not; a running save picks up newer text before it settles.
    let saving: Promise<unknown> = Promise.resolve();
    const track = (attempt: Promise<string | null>) => {
      saving = Promise.allSettled([saving, attempt]);
      settle(attempt);
    };
    const save = (next: string) => {
      if (next === latest()) return;
      track(drafts.save(streamId, next, send));
    };
    const flush = () => {
      editor.current?.flush();
      window.clearTimeout(timer);
      if (pending === null) return;
      const { key, doc } = pending;
      pending = null;
      save(withDoc(latest(), key, doc, linked.current));
    };
    flushNow.current = flush;
    const asDoc = (markdown: string) => (isBlank(fromMarkdown(markdown)) ? "" : markdown);
    const initialDoc = docText(latest(), editing.current, linked.current);
    // What the editor showed before this edit, to tell when it gains or loses all its text.
    let shownDoc = asDoc(initialDoc);
    const instance = createBlockEditor(element, initialDoc, {
      label: "Stream context",
      scrollArea: element.closest<HTMLElement>(".stream-tab-scroll"),
      images,
      onComment: (quote, section) => {
        // Start saving now: the comment's quote is checked against the saved doc.
        flush();
        handlers.current.onComment({ quote, section });
      },
      onChange: (markdown) => {
        const doc = asDoc(markdown);
        const delay = saveDelay(shownDoc, doc);
        shownDoc = doc;
        pending = { key: editing.current, doc };
        window.clearTimeout(timer);
        timer = window.setTimeout(flush, delay);
      },
    });
    editor.current = instance;
    // A draft left by an earlier failed save tries again now the stream is open.
    track(drafts.retry(streamId, send));
    register({
      flush,
      saved: async () => {
        flush();
        await saving;
      },
      persist: async () => {
        flush();
        await saving;
        if (drafts.held(streamId) !== null) {
          const retry = drafts.retry(streamId, send);
          track(retry);
          await retry;
        }
        if (drafts.held(streamId) !== null) {
          throw new Error("Context edits haven't been saved yet.");
        }
      },
      openIssue: async (key, body) => {
        flush();
        editing.current = key;
        instance.load(docText(latest(), key, linked.current));
        if (body !== "") await instance.append(body, false);
      },
      dropIssue: (key) => {
        flush();
        const remaining = linked.current.filter((k) => k !== key);
        save(arranged(latest(), remaining));
        // The dropped doc moved into the first issue's; the editor must not save over it.
        if (editing.current === remaining[0])
          instance.load(docText(latest(), editing.current, remaining));
      },
    });
    const onFocusOut = () => {
      flush();
    };
    element.addEventListener("focusout", onFocusOut);
    return () => {
      element.removeEventListener("focusout", onFocusOut);
      // Flush the editor's own debounce before replacing or destroying its contents.
      flush();
      instance.destroy();
      editor.current = null;
      register({ openIssue: null, dropIssue: null, flush: null, saved: null, persist: null });
    };
  }, [streamId, latest, send, settle, register, images]);

  // Selecting another issue shows its doc, after saving the one you were in. Only a change of
  // selection counts: while a new issue's doc writes in, the selection catches up to it.
  const shown = useRef(selected);
  useEffect(() => {
    const instance = editor.current;
    if (!instance || shown.current === selected) return;
    shown.current = selected;
    if (editing.current === selected) return;
    flushNow.current();
    editing.current = selected;
    instance.load(docText(latest(), selected, linked.current));
  }, [selected, latest]);

  // Whether an agent's edit is typing itself in, counting updates so only the latest one ends it;
  // `typed` changes as one finishes, so the highlight's moment on screen starts then.
  const writing = useRef(false);
  const writes = useRef(0);
  const [typed, setTyped] = useState(0);
  // Someone else changed the context (another window, an accepted AI edit, a restore): show it,
  // unless you're in the doc or a draft is waiting; your next save merges with it then. A save
  // that fails rolls `intent` back; the draft must survive that.
  useEffect(() => {
    const instance = editor.current;
    if (!instance || revision <= saved.current.revision) return;
    if (drafts.held(streamId) !== null) return;
    if (intent !== saved.current.text && instance.hasFocus()) return;
    const changed = intent !== saved.current.text;
    const byAgent = proposals.some((proposal) => proposal.revision > saved.current.revision);
    saved.current = { text: intent, revision };
    if (!changed) return;
    const turn = ++writes.current;
    writing.current = true;
    const typing = instance.update(docText(intent, editing.current, linked.current), byAgent);
    void typing.finally(() => {
      if (writes.current !== turn) return;
      writing.current = false;
      setTyped((count) => count + 1);
    });
  }, [intent, revision, streamId, proposals]);

  // Highlight the sections in the shown doc that agents' edits are in.
  useEffect(() => {
    editor.current?.mark(
      proposals
        .filter((proposal) => docShowing(proposal.doc, keys) === selected)
        .map((proposal) => proposal.section),
    );
  }, [proposals, keys, selected, streamId]);

  // Seeing an agent's edit clears its highlight. It's already saved; History can restore what it
  // replaced. Only edits whose own section is on screen count, and only once the editor has loaded
  // them: one that lands while you type waits until your save merges it in.
  const onScreen = useEditsOnScreen(
    host,
    editor,
    proposals.filter((proposal) => docShowing(proposal.doc, keys) === selected),
    streamId,
  );
  const showing = (ids: readonly ContextProposalId[]) => ids.filter((id) => onScreen.has(id));
  const { mutateAsync: clearEdits, error: clearError } = useDispatch();
  // The edits in the last send that failed. One already cleared elsewhere (another window, or this
  // editor before it remounted) failing the batch isn't worth an error; one still pending is.
  const [failed, setFailed] = useState<readonly string[]>([]);
  const seenNow = useRef<() => readonly ContextProposalId[]>(() => []);
  const sendSeen = useRef<(ids: readonly ContextProposalId[]) => Promise<unknown>>(() =>
    Promise.resolve(),
  );
  const seen = useRef<SeenEdits<ContextProposalId> | null>(null);
  useEffect(() => {
    seenNow.current = () => {
      if (writing.current) return [];
      return showing(editsInView(proposals, keys, selected, saved.current.revision));
    };
    sendSeen.current = async (ids) => {
      try {
        await clearEdits({ type: "accept_context_edits", streamId, proposalIds: [...ids] });
        setFailed([]);
      } catch (error) {
        setFailed(ids);
        throw error;
      }
    };
    seen.current ??= seenEdits({
      inView: () => seenNow.current(),
      send: (ids) => sendSeen.current(ids),
      after: SEEN_AFTER_MS,
      timers: {
        setTimeout: (run, ms) => window.setTimeout(run, ms),
        clearTimeout: (id) => {
          window.clearTimeout(id);
        },
      },
    });
  });
  // What's on screen, loaded or not. The wait starts over as the doc's version changes, which is
  // also when a waiting edit gets loaded, and again once it has typed itself in.
  const inView = showing(editsInView(proposals, keys, selected, Infinity)).join(" ");
  const waitFor = inView !== "" ? `${String(revision)} ${String(typed)} ${inView}` : null;
  useEffect(() => {
    seen.current?.wait(waitFor);
  }, [waitFor]);
  useEffect(() => {
    const element = host.current;
    const controller = seen.current;
    if (element === null || controller === null) return;
    const onType = () => {
      controller.clear();
    };
    element.addEventListener("beforeinput", onType);
    return () => {
      element.removeEventListener("beforeinput", onType);
      controller.stop();
    };
  }, []);
  const clearFailed =
    clearError !== null && failed.some((id) => proposals.some((proposal) => proposal.id === id));

  // Paint open inline threads' quotes wherever the shown doc has them, again as the doc
  // changes. Clicking a highlight brings its thread into focus.
  const ranges = useRef(new Map<string, Range>());
  const anchors = useMemo(
    () =>
      threads.flatMap((thread) =>
        thread.resolvedAt === null && thread.quote !== null
          ? [{ id: thread.id, quote: thread.quote, section: thread.section }]
          : [],
      ),
    [threads],
  );
  useEffect(() => {
    const element = host.current;
    if (!element) return;
    let frame = 0;
    const view = windowOf(element);
    const repaint = () => {
      view.cancelAnimationFrame(frame);
      frame = view.requestAnimationFrame(() => {
        const root = element.querySelector(".blk")?.parentElement ?? element;
        ranges.current = quoteRanges(root, anchors);
        paintQuotes(ranges.current, handlers.current.active?.id ?? null);
      });
    };
    repaint();
    const observer = new MutationObserver(repaint);
    observer.observe(element, { subtree: true, childList: true, characterData: true });
    const onClick = () => {
      const caret = window.getSelection();
      if (!caret?.isCollapsed || caret.anchorNode === null) return;
      const id = threadAt(ranges.current, caret.anchorNode, caret.anchorOffset);
      if (id !== null) handlers.current.onActivate({ id, from: "doc" });
      else if (handlers.current.active !== null) handlers.current.onActivate(null);
    };
    element.addEventListener("click", onClick);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      element.removeEventListener("click", onClick);
      clearQuotes();
    };
  }, [anchors, streamId]);
  // A quote chosen in the comments shows its text in the doc.
  useEffect(() => {
    paintQuotes(ranges.current, active?.id ?? null);
    if (active?.from !== "list") return;
    ranges.current
      .get(active.id)
      ?.startContainer.parentElement?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [active]);

  return (
    <>
      <div ref={host} className="ctx-editor" />
      {imageError && <ErrorNotice error={imageError} />}
      {clearFailed && <ErrorNotice error={apiErrorOf(clearError)} />}
      {dropMissed && (
        <Notice
          onDismiss={() => {
            setDropMissed(false);
          }}
        >
          <p>Another doc opened before the dropped images were added. Drop them again.</p>
        </Notice>
      )}
      {stale !== null ? (
        <div className="ctx-stale" role="alert">
          <span>
            Context changed. Someone else edited the same section while you were typing. Your text
            is kept here and isn't saved.
          </span>
          <Button size="compact" onClick={keepMine}>
            Save mine
          </Button>
        </div>
      ) : (
        dispatch.isError &&
        imageError === null && (
          <ErrorNotice
            error={apiErrorOf(dispatch.error)}
            action={{ label: "Save again", onClick: retry }}
          />
        )
      )}
    </>
  );
}

/**
 * The agents' edits on screen: a block of the section each is in is in view of its window, and that
 * window isn't hidden. An edit to a section the doc doesn't have counts the whole editor; one inside
 * a closed collapsible section waits for it to open. Follows the editor as it redraws; `streamId`
 * names the editor, which is made again for another stream.
 */
function useEditsOnScreen(
  host: RefObject<HTMLElement | null>,
  editor: RefObject<BlockEditor | null>,
  edits: readonly ContextProposal[],
  streamId: StreamId,
): ReadonlySet<ContextProposalId> {
  const [onScreen, setOnScreen] = useState<ReadonlySet<ContextProposalId>>(() => new Set());
  const watched = useRef(edits);
  useEffect(() => {
    watched.current = edits;
  });
  // What to watch changes only when an edit or its section does.
  const watching = edits.map((edit) => `${edit.id} ${edit.section ?? ""}`).join("\n");
  useEffect(() => {
    const element = host.current;
    if (element === null || watching === "") return;
    // An undocked panel's window has its own observer and visibility.
    const view = windowOf(element);
    const observes = typeof view.IntersectionObserver !== "undefined";
    const intersecting = new Set<Element>();
    let targets = new Map<ContextProposalId, readonly Element[]>();
    const update = () => {
      const visible = view.document.visibilityState === "visible";
      const ids = watched.current.flatMap((edit) =>
        visible &&
        (targets.get(edit.id) ?? []).some((target) => !observes || intersecting.has(target))
          ? [edit.id]
          : [],
      );
      setOnScreen((shown) =>
        shown.size === ids.length && ids.every((id) => shown.has(id)) ? shown : new Set(ids),
      );
    };
    const observer = observes
      ? new view.IntersectionObserver((entries) => {
          for (const entry of entries) {
            if (entry.isIntersecting) intersecting.add(entry.target);
            else intersecting.delete(entry.target);
          }
          update();
        })
      : null;
    // The blocks each edit's section shows in, observed as the editor draws them.
    const collect = () => {
      const next = new Map<ContextProposalId, readonly Element[]>(
        watched.current.map((edit) => {
          const blocks = editor.current?.sectionElements(edit.section) ?? null;
          return [edit.id, blocks ?? [element]] as const;
        }),
      );
      const before = new Set([...targets.values()].flat());
      const after = new Set([...next.values()].flat());
      for (const target of before) {
        if (after.has(target)) continue;
        observer?.unobserve(target);
        intersecting.delete(target);
      }
      targets = next;
      for (const target of after) if (!before.has(target)) observer?.observe(target);
      update();
    };
    const redraws = new view.MutationObserver(collect);
    redraws.observe(element, { childList: true, subtree: true });
    view.document.addEventListener("visibilitychange", update);
    collect();
    return () => {
      observer?.disconnect();
      redraws.disconnect();
      view.document.removeEventListener("visibilitychange", update);
    };
  }, [host, editor, watching, streamId]);
  return onScreen;
}
