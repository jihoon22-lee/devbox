import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import type { Cell, CellValue, Field } from "../../../rpc/gen/rpc";
import { OptionList } from "./OptionList";
import { TextCell } from "./TextCell";

export interface EditorProps {
  field: Field;
  replacement?: boolean;
  cell: Cell | undefined;
  label: string;
  onSave(value: CellValue | null, then: "stay" | "next" | "previous"): void;
  onUnchanged?(then: "stay" | "next" | "previous"): void;
  onInvalid(typed: string): void;
  onCancel(): void;
}

export function CellEditor(props: EditorProps): ReactNode {
  const { field, cell, label } = props;
  const anchor = useRef<HTMLSpanElement>(null);
  const [at, place] = useState<DOMRect>();
  const options = field.type === "select" || field.type === "status" || field.type === "multi";
  useLayoutEffect(() => {
    if (anchor.current) place((anchor.current.parentElement ?? anchor.current).getBoundingClientRect());
  }, []);
  if (field.type === "checkbox") return null;
  if (!options) return <TextCell {...props} />;
  const value = cell?.value ?? null;
  return (
    <>
      <span ref={anchor} />
      {at && (
        <OptionList
          label={label}
          field={field}
          at={at}
          value={typeof value === "string" ? value : null}
          onClose={props.onCancel}
          onChoose={(v) => props.onSave(v, "stay")}
          editor={{ value, onSave: props.onSave, onUnchanged: props.replacement ? props.onUnchanged : undefined }}
        />
      )}
    </>
  );
}
