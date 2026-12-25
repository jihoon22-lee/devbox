import { Fragment, useState } from "react";
import type { Row, RowOfNote, ShownDatabase } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { otherProperties } from "../editor/drawn/properties";
import { readAgain, settleNote } from "../rewrite";
import { ChangeNotes } from "./ChangeNotes";
import { once } from "./once";
import { RowValue } from "./RowValue";
import { changeFor, useRowChanges, valueName } from "./rowChanges";
import s from "./rowPanel.module.css";
import { definitionReason, rowReason } from "./texts";

interface Props {
  answer: RowOfNote;
  front: string;
  reload(): Promise<RowOfNote | null>;
  onOpen(path: string): void;
  onSource(line: number): void;
}
function FreshId({ row, database, reload }: { row: Row; database: ShownDatabase; reload: Props["reload"] }) {
  const { client, state } = useRpcSession();
  const [confirm, ask] = useState(false);
  const [busy, wait] = useState(false);
  const [error, tell] = useState("");
  const send = async () => {
    if (busy || state !== "ready") return;
    wait(true);
    tell("");
    const { path, id } = row;
    const result = await once(
      client,
      async () => {
        await settleNote(path);
        return client.call("notes.row_update", { path, database, row: id, change: { kind: "new_id" }, view: null });
      },
      async () => {
        const current = await client.call("notes.row", { at: { by: "path", path } });
        if (
          current.database !== database.id ||
          current.row?.path !== path ||
          !current.row.id ||
          current.row.problem ||
          current.row.id === id
        )
          return null;
        return { path, row: current.row.id, value: null, left: null };
      },
    );
    if ("done" in result) {
      readAgain(path);
      await reload();
      ask(false);
    } else
      tell(
        "refused" in result
          ? visible(messageFor(result.refused.code, result.refused.detail).title)
          : "저장됐는지 확인하지 못했습니다.",
      );
    wait(false);
  };
  return confirm ? (
    <div>
      <p>이 노트에 새 행 ID를 붙입니다. 다른 노트는 그대로입니다.</p>
      <button type="button" aria-disabled={busy || state !== "ready"} onClick={() => void send()}>
        새 행으로 만들기
      </button>
      <button
        type="button"
        aria-disabled={busy}
        onClick={() => {
          if (!busy) ask(false);
        }}
      >
        취소
      </button>
      {error && <span role="alert">{error}</span>}
    </div>
  ) : (
    <button type="button" onClick={() => ask(true)}>
      새 행으로 만들기
    </button>
  );
}

export function RowPanel({ answer, front, reload, onOpen, onSource }: Props) {
  const [collapsed, collapse] = useKept("row-collapsed", false);
  const pending = useRowChanges((s) => s.changes);
  // Keep field order and the original value fixed until the editor finishes.
  const [editing, hold] = useState<RowOfNote>();
  const { row, database: id, page, definition, problem } = editing ?? answer;
  if (!row || !id) return null;
  const fields = definition?.fields ?? [];
  const database = page && definition ? { id, path: page.path, fieldsRev: definition.fieldsRev } : undefined;
  const other = otherProperties(front, new Set(["devbox-row", ...fields.map((field) => field.key)]));
  const names = fields.flatMap((field) => {
    const cell = Object.hasOwn(row.cells, field.key) ? row.cells[field.key] : undefined;
    return cell?.value != null ? [visible(field.name) + " " + valueName(field, cell.value)] : [];
  });
  const source = () => onSource(1);
  return (
    <section className={s.rowPanel} aria-label="행 속성">
      <button type="button" className={s.rowToggle} aria-expanded={!collapsed} onClick={() => collapse(!collapsed)}>
        {collapsed ? ["행 속성", ...names].join(" · ") : "행 속성"}
      </button>
      {!collapsed && (
        <>
          {page && (
            <button type="button" onClick={() => onOpen(page.path)}>
              {visible(page.title)}의 행
            </button>
          )}
          {!page ? (
            <div>데이터베이스 ‘{visible(id)}’의 페이지를 찾지 못했습니다. 값은 원문에서 볼 수 있습니다.</div>
          ) : problem ? (
            <div role="alert">데이터베이스를 그리지 못했습니다. {definitionReason(problem, id)}</div>
          ) : row.problem ? (
            <div role="alert">
              {rowReason(row.problem, row.path)}
              <button type="button" onClick={source}>
                원문에서 열기
              </button>
              {database && row.problem.kind === "same_id" && (
                <FreshId key={row.id} row={row} database={database} reload={reload} />
              )}
            </div>
          ) : (
            database && (
              <dl className={s.rowFields}>
                {fields.map((field) => (
                  <Fragment key={field.key}>
                    <dt>{visible(field.name)}</dt>
                    <dd>
                      <RowValue
                        database={database}
                        row={row}
                        field={field}
                        pending={!!changeFor(pending, id, row, field.key)}
                        reload={reload}
                        onSource={onSource}
                        hold={(on) => hold(on ? answer : undefined)}
                      />
                    </dd>
                  </Fragment>
                ))}
              </dl>
            )
          )}
          {other && (
            <button type="button" onClick={source}>
              그 밖의 속성 {visible(other)}
            </button>
          )}
        </>
      )}
      {page && (
        <ChangeNotes
          path={page.path}
          id={id}
          fields={fields}
          shown={fields.map((f) => f.key)}
          groups={[{ option: null, count: 1, rows: [row], more: false }]}
          verified={!!database && !problem && !row.problem}
          reread={reload}
        />
      )}
    </section>
  );
}
