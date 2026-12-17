import {
  useEffect,
  useEffectEvent,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type Ref,
} from "react";

import { createBlockEditor, type BlockEditor } from "../lib/blockEditor";
import { editsLosslessly } from "../lib/pullRequestBody";
import { Notice } from "./Notice";
import { Prose } from "./Prose";
import { Tabs } from "./Tabs";
import { TextArea } from "./TextArea";

export interface DescriptionEditorHandle {
  /** The description now, including an edit the Preview hasn't reported yet. */
  current: () => string;
}

type View = "preview" | "markdown";

const VIEWS = [
  { value: "preview", label: "Preview" },
  { value: "markdown", label: "Markdown" },
] as const;

/**
 * A Markdown description, edited as formatted text (Preview) or as its source
 * (Markdown). Both edit the same text; an edit in the Preview normalizes the
 * Markdown's formatting. Markdown it would show differently on GitHub is shown
 * formatted but read-only, and edited in the Markdown tab.
 * While `typed` is set, the Preview shows that text typing out instead.
 */
export function DescriptionEditor({
  value,
  onChange,
  label,
  placeholder,
  typed = null,
  ref,
}: {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder: string;
  typed?: string | null;
  ref?: Ref<DescriptionEditorHandle>;
}) {
  const [view, setView] = useState<View>("preview");
  const host = useRef<HTMLDivElement>(null);
  const typedFrame = useRef<HTMLDivElement>(null);
  const editor = useRef<BlockEditor | null>(null);
  // The description as last passed in or reported by the Preview.
  const latest = useRef(value);
  // What the Preview's editor holds; a different value came from elsewhere and is loaded into it.
  const loaded = useRef(value);
  // The Preview's own last edit: it can always keep editing what it wrote.
  const [written, setWritten] = useState<string | null>(null);
  useLayoutEffect(() => {
    latest.current = value;
  }, [value]);
  const editable = useMemo(() => value === written || editsLosslessly(value), [value, written]);
  const active = view === "preview" && editable && typed === null;

  const report = useEffectEvent((markdown: string) => {
    latest.current = markdown;
    loaded.current = markdown;
    setWritten(markdown);
    onChange(markdown);
  });
  useEffect(() => {
    const element = host.current;
    if (!active || element === null) return;
    const instance = createBlockEditor(element, latest.current, {
      label,
      placeholder,
      inDialog: true,
      scrollArea: element.parentElement,
      onChange: report,
    });
    loaded.current = latest.current;
    editor.current = instance;
    return () => {
      // Report a waiting edit before the editor goes, so switching tabs never loses it,
      // unless a new description from outside replaced what the editor held.
      if (latest.current === loaded.current) instance.flush();
      instance.destroy();
      editor.current = null;
    };
  }, [active, label, placeholder]);
  useEffect(() => {
    if (editor.current === null || value === loaded.current) return;
    loaded.current = value;
    editor.current.load(value);
  }, [value]);

  // Keep the newest line in view as a long description types out.
  useEffect(() => {
    const frame = typedFrame.current;
    if (frame) frame.scrollTop = frame.scrollHeight;
  }, [typed]);

  useImperativeHandle(
    ref,
    () => ({
      current: () => {
        editor.current?.flush();
        return latest.current;
      },
    }),
    [],
  );

  return (
    <div className="description-editor">
      <Tabs label="Description" value={view} onChange={setView} items={VIEWS} />
      {view === "markdown" ? (
        <TextArea
          className="description-source"
          label={label}
          placeholder={placeholder}
          mono
          value={value}
          onChange={onChange}
        />
      ) : typed !== null ? (
        <div ref={typedFrame} className="description-frame description-typed" aria-hidden="true">
          <Prose text={typed} />
          {typed !== "" && <span className="ai-caret" />}
        </div>
      ) : editable ? (
        <div className="description-frame">
          <div ref={host} />
        </div>
      ) : (
        <>
          <Notice
            size="compact"
            action={{
              label: "Edit Markdown",
              variant: "link",
              onClick: () => {
                setView("markdown");
              },
            }}
          >
            Editing here would rewrite some of this Markdown, so it’s read-only.
          </Notice>
          <div className="description-frame">
            <Prose text={value} />
          </div>
        </>
      )}
    </div>
  );
}
