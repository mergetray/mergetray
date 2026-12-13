import { Eyebrow } from "./Eyebrow";
import { Box } from "./Box";
import type { UseMutationResult } from "@tanstack/react-query";
import type { ReactNode } from "react";

import { apiErrorOf } from "../api";
import type { SourceResolution } from "../bindings/SourceResolution";
import type { SourceFacts } from "../lib/sources";
import { Button } from "./Button";
import { TextInput } from "./TextInput";
import { ErrorNotice } from "./ErrorNotice";

/** An issue reference to look up, the lookup's error, and the found issue's facts. */
export function IssueLookup({
  reference,
  onReferenceChange,
  placeholder,
  lookup,
  onLookup,
  facts,
  children,
}: {
  reference: string;
  onReferenceChange: (reference: string) => void;
  placeholder: string;
  lookup: UseMutationResult<SourceResolution, Error, string>;
  onLookup: (reference: string) => void;
  facts: SourceFacts | null;
  /** The facts box's body, after its "From {tracker}" eyebrow. */
  children: ReactNode;
}) {
  return (
    <>
      <form
        className="row"
        onSubmit={(event) => {
          event.preventDefault();
          if (reference.trim() !== "") onLookup(reference);
        }}
      >
        <TextInput
          className="grow"
          label="Issue reference"
          placeholder={placeholder}
          value={reference}
          autoFocus
          onChange={onReferenceChange}
        />
        <Button
          loading={lookup.isPending}
          type="submit"
          variant="outline"
          size="large"
          disabled={lookup.isPending || reference.trim() === ""}
        >
          {lookup.isPending ? "Looking up…" : "Look up"}
        </Button>
      </form>

      {lookup.isError && <ErrorNotice error={apiErrorOf(lookup.error)} />}

      {facts && (
        <Box variant="sunken" className="gap-1">
          <Eyebrow as="p">From {facts.tracker} · not editable</Eyebrow>
          {children}
        </Box>
      )}
    </>
  );
}
