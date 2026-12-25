import { useLayoutEffect, useRef, useState } from "react";
import type { CellValue, Field, Row, ShownDatabase } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { CellEditor } from "./CellEditor";
import { IssueMenu } from "./IssueMenu";
import { changeValue, keepInvalid, type PendingChange, useRowChanges, valueName } from "./rowChanges";
import { beginRow, type RowEvidence, watchRow } from "./rowEvidence";

interface Props {
  field: Field;
  row: Row;
  database: ShownDatabase;
  pending?: PendingChange;
  reload(): Promise<unknown>;
  onSource(): void;
  hold(on: boolean): void;
}
type Move = "stay" | "next" | "previous";
export function RowValue({ field, row, database, pending, reload, onSource, hold }: Props) {
  const { client, state } = useRpcSession();
  const frozen = useRowChanges((s) => s.frozen);
  const button = useRef<HTMLButtonElement>(null);
  const back = useRef<HTMLElement>(undefined);
  useLayoutEffect(() => {
    const target = back.current;
    back.current = undefined;
    target?.focus({ preventScroll: true });
  });
  const [session, open] = useState<{ mode: "edit" | "empty" | "issue"; evidence?: RowEvidence }>();
  const evidence = session?.evidence;
  useLayoutEffect(() => evidence && watchRow(evidence), [evidence]);
  const cell = Object.hasOwn(row.cells, field.key) ? row.cells[field.key] : undefined;
  const was = cell?.value ?? null;
  const label = visible(field.name);
  const blocked = !!pending || frozen || state !== "ready";
  const original = {
    database,
    row: row.id,
    path: row.path,
    title: row.title,
    field,
    was,
    evidence: evidence ?? beginRow(database.id, row),
  };
  function finish(move: Move = "stay") {
    const self = button.current;
    const buttons = Array.from(self?.closest("dl")?.querySelectorAll<HTMLElement>("[data-row-value]") ?? []);
    const target = buttons[buttons.indexOf(self!) + (move === "next" ? 1 : move === "previous" ? -1 : 0)] ?? self;
    open(undefined);
    hold(false);
    if (
      self?.isConnected &&
      (move !== "stay" ||
        self.parentElement?.contains(document.activeElement) ||
        document.activeElement?.closest('[role="listbox"],[role="dialog"]'))
    )
      back.current = target ?? undefined;
  }
  function save(value: CellValue | null, move: Move = "stay") {
    void changeValue(client, { ...original, value }, reload);
    if (session) finish(move);
  }
  function start() {
    if (blocked || session) return;
    if (field.type === "checkbox" && !cell?.issue) return save(was === "true" ? "false" : "true");
    hold(true);
    open({
      mode: cell?.issue ? "issue" : "edit",
      evidence: beginRow(database.id, row),
    });
  }
  const sending = pending?.state === "sending" || pending?.state === "checking";
  const shown = sending ? valueName(field, pending.value) : cell?.issue ? "확인 필요" : valueName(field, was);
  return (
    <>
      <button
        ref={button}
        type="button"
        data-row-value=""
        hidden={!!session && session.mode !== "issue"}
        aria-disabled={blocked}
        aria-label={label + " " + shown}
        onClick={start}
        onKeyDown={(e) => {
          if (blocked || e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.repeat && ["Enter", " ", "F2", "Backspace", "Delete"].includes(e.key)) {
            e.preventDefault();
            return;
          }
          if (e.key === "F2") {
            e.preventDefault();
            start();
          }
          if (!cell?.issue && (e.key === "Backspace" || e.key === "Delete")) {
            e.preventDefault();
            save(null);
          }
        }}
      >
        {shown}
      </button>
      {sending && <span>저장하는 중</span>}
      {session?.mode === "issue" ? (
        <IssueMenu
          client={client}
          field={field}
          row={row}
          cell={cell}
          offline={blocked}
          onClose={() => finish()}
          onSource={onSource}
          onEdit={(empty) => open({ ...session, mode: empty ? "empty" : "edit" })}
          onFix={save}
        />
      ) : (
        session && (
          <CellEditor
            field={field}
            replacement={session.mode === "empty"}
            cell={session.mode === "empty" ? undefined : cell}
            label={label}
            onSave={save}
            onCancel={() => finish()}
            onUnchanged={finish}
            onInvalid={(typed) => {
              keepInvalid(original, typed);
              finish();
            }}
          />
        )
      )}
    </>
  );
}
