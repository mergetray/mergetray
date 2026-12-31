import { useState } from "react";

import { apiErrorOf } from "../api";
import {
  pickDingusSkinFile,
  saveDingusSkinFile,
  useDingusSkins,
  useDispatch,
  useGenerateDingusSkin,
} from "../api/queries";
import type { DingusSkin } from "../bindings/DingusSkin";
import { MAX_ASSISTANT_NAME_CHARS } from "../lib/dingus/assistantName";
import { checkSkin } from "../lib/dingus/check";
import { fixRequest, makeSkin, type MadeSkin, type MakeStage } from "../lib/dingus/maker";
import { readSkinFile } from "../lib/dingus/skinFile";
import { skinKey, useSkinFailure } from "../lib/dingus/skinHealth";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { MoreIcon, OracleIcon } from "./Icons";
import { Menu } from "./Menu";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { SkinPreview } from "./SkinPreview";
import { Spinner } from "./Spinner";
import { TextArea } from "./TextArea";
import { TextInput } from "./TextInput";

const THUMBNAIL = 40;

/** A failure shown as text, whatever threw it. */
const describe = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Dingus's skins: the wizard and the ones the person made or imported, and the maker. */
export function DingusSkinSettings() {
  const skins = useDingusSkins();
  const dispatch = useDispatch();
  /** The maker, for a new skin (null) or refining a saved one. */
  const [making, setMaking] = useState<{ base: DingusSkin | null } | null>(null);
  const [renaming, setRenaming] = useState<DingusSkin | null>(null);
  /** The skin whose description is open for editing in its row. */
  const [describing, setDescribing] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<DingusSkin | null>(null);
  const [fileProblem, setFileProblem] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const data = skins.data;
  const active = data?.skins.find((skin) => skin.id === data.active) ?? null;
  const failure = useSkinFailure(active === null ? null : skinKey(active));

  const importSkin = async () => {
    setFileProblem(null);
    const contents = await pickDingusSkinFile();
    if (contents === null) return;
    setImporting(true);
    try {
      // Tried out before it's saved, like a skin made here, once it's a file the core would take.
      const { source } = readSkinFile(contents);
      const check = await checkSkin(source);
      if (check.problems.length > 0) {
        setFileProblem(`That skin doesn't work: ${check.problems.join(" ")}`);
        return;
      }
      await dispatch.mutateAsync({ type: "import_dingus_skin", contents });
    } catch (error) {
      setFileProblem(describe(error));
    } finally {
      setImporting(false);
    }
  };

  const exportSkin = (skin: DingusSkin) => {
    setFileProblem(null);
    saveDingusSkinFile(skin.id).catch((error: unknown) => {
      setFileProblem(apiErrorOf(error).message);
    });
  };

  return (
    <div className="flex flex-col gap-3">
      {skins.isError && <ErrorNotice error={apiErrorOf(skins.error)} />}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {fileProblem !== null && (
        <Notice
          tone="danger"
          onDismiss={() => {
            setFileProblem(null);
          }}
        >
          <p>{fileProblem}</p>
        </Notice>
      )}
      {active !== null && failure !== null && (
        <Notice
          tone="warning"
          action={{
            label: "Refine",
            onClick: () => {
              setMaking({ base: active });
            },
          }}
        >
          <p>
            “{active.name}” stopped working, so the built-in wizard is showing instead. {failure}
          </p>
        </Notice>
      )}
      {data && (
        <ul className="m-0 flex list-none flex-col gap-1 p-0">
          <SkinRow
            name="Wizard"
            note="Built in"
            picture={<OracleIcon size={THUMBNAIL * 0.8} />}
            inUse={data.active === null}
            disabled={dispatch.isPending}
            onUse={() => {
              dispatch.mutate({ type: "use_dingus_skin", skinId: null });
            }}
          />
          {data.skins.map((skin) => (
            <SkinRow
              key={skin.id}
              name={skin.name}
              note={skin.description}
              picture={<img src={skin.picture} alt="" width={THUMBNAIL} height={THUMBNAIL} />}
              inUse={data.active === skin.id}
              disabled={dispatch.isPending}
              onUse={() => {
                dispatch.mutate({ type: "use_dingus_skin", skinId: skin.id });
              }}
              editor={
                describing === skin.id ? (
                  <SkinDescriptionEditor
                    skin={skin}
                    onDone={() => {
                      setDescribing(null);
                    }}
                  />
                ) : undefined
              }
              menu={[
                {
                  label: "Refine",
                  onSelect: () => {
                    setMaking({ base: skin });
                  },
                },
                {
                  label: "Rename",
                  onSelect: () => {
                    setRenaming(skin);
                  },
                },
                {
                  label: "Edit description",
                  onSelect: () => {
                    setDescribing(skin.id);
                  },
                },
                {
                  label: "Export",
                  onSelect: () => {
                    exportSkin(skin);
                  },
                },
                { type: "separator" },
                {
                  label: "Delete",
                  onSelect: () => {
                    setDeleting(skin);
                  },
                },
              ]}
            />
          ))}
        </ul>
      )}
      {making === null ? (
        <div className="flex gap-2">
          <Button
            size="compact"
            onClick={() => {
              setMaking({ base: null });
            }}
          >
            New skin
          </Button>
          <Button size="compact" loading={importing} onClick={() => void importSkin()}>
            Import
          </Button>
        </div>
      ) : (
        <SkinMaker
          key={making.base?.id ?? "new"}
          base={making.base}
          onDone={() => {
            setMaking(null);
          }}
        />
      )}
      {renaming !== null && (
        <RenameSkinDialog
          skin={renaming}
          onClose={() => {
            setRenaming(null);
          }}
        />
      )}
      {deleting !== null && (
        <DeleteSkinDialog
          skin={deleting}
          onClose={() => {
            setDeleting(null);
          }}
        />
      )}
    </div>
  );
}

function SkinRow({
  name,
  note,
  picture,
  inUse,
  disabled,
  onUse,
  menu,
  editor,
}: {
  name: string;
  note: string;
  picture: React.ReactNode;
  inUse: boolean;
  disabled: boolean;
  onUse: () => void;
  menu?: Parameters<typeof Menu>[0]["items"];
  /** Shown under the row in place of its note, such as the description editor. */
  editor?: React.ReactNode | undefined;
}) {
  return (
    <li className="flex flex-col gap-2 rounded-[var(--radius)] px-2 py-1.5 hover:bg-[var(--surface-muted)]">
      <div className="flex items-center gap-3">
        <span
          className="grid shrink-0 place-items-center"
          style={{ width: THUMBNAIL, height: THUMBNAIL }}
        >
          {picture}
        </span>
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">{name}</span>
          {note !== "" && editor === undefined && (
            <span className="truncate text-xs text-[var(--text-muted)]">{note}</span>
          )}
        </span>
        {inUse ? (
          <Badge tone="accent">In use</Badge>
        ) : (
          <Button size="compact" disabled={disabled} onClick={onUse}>
            Use
          </Button>
        )}
        {menu !== undefined && (
          <Menu
            label={`More for ${name}`}
            icon={<MoreIcon />}
            variant="ghost"
            size="compact"
            align="end"
            items={menu}
          />
        )}
      </div>
      {editor}
    </li>
  );
}

/**
 * Edits what a skin was asked to be, in its row. Only the description changes:
 * the skin isn't written again. Refine uses the new description next time.
 */
export function SkinDescriptionEditor({ skin, onDone }: { skin: DingusSkin; onDone: () => void }) {
  const describe = useDispatch();
  const [draft, setDraft] = useState(skin.description);
  const unchanged = draft.trim() === skin.description.trim();
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (unchanged || describe.isPending) return;
        describe.mutate(
          { type: "describe_dingus_skin", skinId: skin.id, description: draft },
          { onSuccess: onDone },
        );
      }}
    >
      {describe.isError && <ErrorNotice error={apiErrorOf(describe.error)} />}
      <TextArea
        label="Description"
        value={draft}
        onChange={setDraft}
        rows={3}
        autoGrow
        maxRows={10}
        autoFocus
        disabled={describe.isPending}
      />
      <p className="m-0 text-xs text-[var(--text-muted)]">
        Saving doesn't change the skin. Refine uses the new description.
      </p>
      <div className="flex justify-end gap-2">
        <Button size="compact" disabled={describe.isPending} onClick={onDone}>
          Cancel
        </Button>
        <Button
          type="submit"
          variant="solid"
          size="compact"
          loading={describe.isPending}
          disabled={unchanged || describe.isPending}
        >
          Save
        </Button>
      </div>
    </form>
  );
}

/** Status while a skin is being made. */
const STAGE_TEXT: Record<MakeStage, string> = {
  writing: "Writing the skin. This can take a few minutes.",
  checking: "Trying it out in every mood…",
  fixing: "The first version didn't work. Fixing it…",
};

/** A name from the first few words of a description. */
function nameFrom(description: string) {
  const words = description.trim().split(/\s+/).slice(0, 4).join(" ");
  const name = words.replace(/[.,;:!?]+$/, "");
  if (name === "") return "";
  // It names the assistant, so it has to fit the limit; cut at a word if it can.
  const capitalized = `${name.charAt(0).toUpperCase()}${name.slice(1)}`;
  if (Array.from(capitalized).length <= MAX_ASSISTANT_NAME_CHARS) return capitalized;
  const clipped = Array.from(capitalized).slice(0, MAX_ASSISTANT_NAME_CHARS).join("");
  const atWord = clipped.slice(0, clipped.lastIndexOf(" "));
  return (atWord === "" ? clipped : atWord).trim();
}

/**
 * Describe → write → try out → preview → refine → save. The agent writes the
 * skin in the core; each version is tried in the sandbox before it's shown.
 */
export function SkinMaker({ base, onDone }: { base: DingusSkin | null; onDone: () => void }) {
  const generate = useGenerateDingusSkin();
  const save = useDispatch();
  const use = useDispatch();
  const [description, setDescription] = useState(base?.description ?? "");
  const [change, setChange] = useState("");
  const [name, setName] = useState(base?.name ?? "");
  const [tried, setTried] = useState<MadeSkin | null>(
    base === null
      ? null
      : {
          source: base.source,
          problems: [],
          picture: base.picture,
          leftOut: base.leftOut,
          retried: false,
        },
  );
  const [stage, setStage] = useState<MakeStage | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const working = stage !== null;
  const ready = tried?.problems.length === 0 && tried.picture !== null;

  /**
   * Writes a new skin, or revises the current one as `feedback` asks. A version
   * that fails its tryout goes back to the agent once before it's shown.
   */
  const write = (feedback: string | null) => {
    setFailure(null);
    makeSkin(
      { description, previous: feedback === null ? null : (tried?.source ?? null), feedback },
      {
        generate: (request) => generate.mutateAsync(request),
        check: checkSkin,
        onStage: setStage,
      },
    )
      .then((made) => {
        setChange("");
        if (name === "") setName(nameFrom(description));
        setTried(made);
      })
      .catch(setFailure)
      .finally(() => {
        setStage(null);
      });
  };

  /** The skin this maker saved to, so trying again doesn't save a second one. */
  const [savedId, setSavedId] = useState<DingusSkin["id"] | null>(base?.id ?? null);
  const keeping = save.isPending || use.isPending;

  /** Saves, then puts it in use if asked. Stays open, with the reason, if either fails. */
  const keep = async (andUse: boolean) => {
    if (tried?.picture == null) return;
    save.reset();
    use.reset();
    try {
      const outcome = await save.mutateAsync({
        type: "save_dingus_skin",
        skinId: savedId,
        name,
        description,
        source: tried.source,
        picture: tried.picture,
      });
      if (outcome.type !== "dingus_skin_saved") return;
      setSavedId(outcome.skin.id);
      if (andUse) await use.mutateAsync({ type: "use_dingus_skin", skinId: outcome.skin.id });
      onDone();
    } catch {
      // Shown from `save.error` or `use.error`.
    }
  };

  return (
    <section className="flex flex-col gap-3 rounded-[var(--radius)] border border-solid border-[var(--border)] p-3">
      <h3 className="m-0 text-sm font-medium">
        {base === null ? "New skin" : `Refine “${base.name}”`}
      </h3>
      {failure !== null && <ErrorNotice error={apiErrorOf(failure)} />}
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      {use.isError && <ErrorNotice error={apiErrorOf(use.error)} />}
      {tried === null ? (
        <form
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            write(null);
          }}
        >
          <TextArea
            label="Describe it"
            placeholder="A calm floating orb that pulses while it thinks and flares orange when it needs me"
            value={description}
            onChange={setDescription}
            rows={3}
            autoFocus
            disabled={working}
          />
          <div className="flex justify-end gap-2">
            <Button size="compact" disabled={working} onClick={onDone}>
              Cancel
            </Button>
            <Button
              type="submit"
              variant="solid"
              size="compact"
              loading={working}
              disabled={working || description.trim() === ""}
            >
              Make skin
            </Button>
          </div>
        </form>
      ) : (
        <>
          {tried.problems.length > 0 && !working && (
            <Notice
              tone="danger"
              action={{
                label: "Fix it",
                onClick: () => {
                  write(fixRequest(tried.problems));
                },
              }}
            >
              <p>This version doesn't work yet.</p>
              <ul className="m-0 mt-1 list-disc pl-4">
                {tried.problems.map((problem) => (
                  <li key={problem}>{problem}</li>
                ))}
              </ul>
            </Notice>
          )}
          {tried.leftOut.length > 0 && !working && (
            <Notice tone="warning">
              <p>
                Some of what you asked for is beyond what a skin can do, so it does this instead:
              </p>
              <ul className="m-0 mt-1 list-disc pl-4">
                {tried.leftOut.map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            </Notice>
          )}
          {ready && !working && (
            <>
              <SkinPreview skin={{ source: tried.source, picture: tried.picture ?? "" }} />
              {tried.retried && (
                <p className="m-0 text-xs text-[var(--text-muted)]">
                  The first version failed its tryout, so it was fixed automatically.
                </p>
              )}
            </>
          )}
          <form
            className="flex flex-col gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              write(change);
            }}
          >
            <TextArea
              label="Change something"
              placeholder="Make calling louder"
              value={change}
              onChange={setChange}
              rows={2}
              disabled={working}
            />
            <div className="flex justify-end">
              <Button
                type="submit"
                size="compact"
                loading={working}
                disabled={working || change.trim() === ""}
              >
                Change
              </Button>
            </div>
          </form>
          <form
            className="flex flex-col gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              void keep(true);
            }}
          >
            <TextInput label="Name" value={name} onChange={setName} disabled={working || keeping} />
            <p className="m-0 text-xs text-[var(--text-muted)]">
              While it's in use, this is what the assistant is called. Up to{" "}
              {MAX_ASSISTANT_NAME_CHARS} characters.
            </p>
            <div className="flex justify-end gap-2">
              <Button size="compact" disabled={keeping} onClick={onDone}>
                Cancel
              </Button>
              <Button
                size="compact"
                disabled={!ready || working || keeping || name.trim() === ""}
                onClick={() => {
                  void keep(false);
                }}
              >
                Save
              </Button>
              <Button
                type="submit"
                variant="solid"
                size="compact"
                loading={keeping}
                disabled={!ready || working || keeping || name.trim() === ""}
              >
                Save and use
              </Button>
            </div>
          </form>
        </>
      )}
      {stage !== null && (
        <p className="m-0 flex items-center gap-2 text-sm text-[var(--text-muted)]">
          <Spinner label="Working" />
          {STAGE_TEXT[stage]}
        </p>
      )}
    </section>
  );
}

function RenameSkinDialog({ skin, onClose }: { skin: DingusSkin; onClose: () => void }) {
  const rename = useDispatch();
  const [name, setName] = useState(skin.name);
  const unchanged = name.trim() === "" || name.trim() === skin.name;
  return (
    <Modal
      open
      onClose={onClose}
      title="Rename skin"
      busy={rename.isPending}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            className="button-primary"
            variant="solid"
            loading={rename.isPending}
            disabled={unchanged || rename.isPending}
            onClick={() => {
              rename.mutate(
                { type: "rename_dingus_skin", skinId: skin.id, name },
                { onSuccess: onClose },
              );
            }}
          >
            Rename
          </Button>
        </>
      }
    >
      {rename.isError && <ErrorNotice error={apiErrorOf(rename.error)} />}
      <TextInput label="Name" value={name} onChange={setName} autoFocus />
      <p className="m-0 text-xs text-[var(--text-muted)]">
        While it's in use, this is what the assistant is called. Up to {MAX_ASSISTANT_NAME_CHARS}{" "}
        characters.
      </p>
    </Modal>
  );
}

function DeleteSkinDialog({ skin, onClose }: { skin: DingusSkin; onClose: () => void }) {
  const remove = useDispatch();
  return (
    <Modal
      open
      onClose={onClose}
      title={`Delete “${skin.name}”?`}
      busy={remove.isPending}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            className="button-primary"
            variant="solid"
            loading={remove.isPending}
            disabled={remove.isPending}
            onClick={() => {
              remove.mutate(
                { type: "delete_dingus_skin", skinId: skin.id },
                { onSuccess: onClose },
              );
            }}
          >
            Delete
          </Button>
        </>
      }
    >
      {remove.isError && <ErrorNotice error={apiErrorOf(remove.error)} />}
      <p className="m-0">
        Export it first to keep a copy. If it's in use, the built-in wizard comes back.
      </p>
    </Modal>
  );
}
