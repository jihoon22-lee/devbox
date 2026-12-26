import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { Field, NoteHit, RowMade, RowPreview, SeenValue } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { stem } from "../notePaths";
import s from "../notes.module.css";
import { readAgain, settleNote } from "../rewrite";
import { useNoteSearch } from "../useNoteSearch";
import type { RowActionProps } from "./CreateRow";
import { collision, failure, lookup, requestId, useCreation } from "./creation";
import { creationId, validId } from "./ids";
import { fileRevision } from "./rowEvidence";
import type { LoadedGroup } from "./useDatabase";

function label(field: Field | undefined, { value }: SeenValue) {
  const bad = "확인 필요";
  if (!field || value === null) return bad;
  const items = Array.isArray(value) ? [...new Set(value)] : [value];
  if (field.type !== "multi" && items.reduce((n, v) => n + Array.from(v).length, 0) > 1000) return bad;
  if (field.type === "multi" || field.type === "select" || field.type === "status") {
    if (field.type !== "multi" && Array.isArray(value)) return bad;
    const names = items.map((item) => field.options?.find((o) => o.value === item)?.name);
    return names.includes(undefined) ? bad : visible(names.join(", "));
  }
  if (typeof value !== "string") return bad;
  if (
    field.type === "number" &&
    (value.length > 64 || !/^(-?)(0|[1-9][0-9]*)(\.[0-9]+)?$/.test(value) || !Number.isFinite(Number(value)))
  )
    return bad;
  if (
    field.type === "date" &&
    (!/^\d{4}-\d\d-\d\d$/.test(value) ||
      value.startsWith("0000") ||
      !Number.isFinite(Date.parse(value)) ||
      new Date(value).toISOString().slice(0, 10) !== value)
  )
    return bad;
  if (field.type === "checkbox" && value !== "true" && value !== "false") return bad;
  return visible(value);
}
function attachmentError(error: unknown) {
  return error instanceof RpcError && error.code === "notes.open_unsaved"
    ? "노트에 저장하지 않은 편집이 있습니다. 그 노트를 저장한 뒤 다시 시도해 주세요."
    : failure(error);
}

type Props = RowActionProps & { fields: Field[]; groups: LoadedGroup[]; total: number };
export function AttachNote({ database, onMade, onClose, fields, groups, total, refresh }: Props) {
  const [query, search] = useState("");
  const { items, error, truncated } = useNoteSearch(query);
  const templates = useRpcQuery("notes.templates", {});
  const folder = templates.data?.folder;
  const [chosen, choose] = useState<NoteHit>();
  const [preview, display] = useState<RowPreview & { database: Props["database"] }>();
  const shown =
    preview &&
    preview.path === chosen?.path &&
    preview.database.fieldsRev === database.fieldsRev &&
    preview.database.path === database.path &&
    preview.database.id === database.id
      ? preview
      : undefined;
  const { qc } = useRpcSession();
  const [refreshing, wait] = useState(false);
  const [id, setId] = useState("");
  const seen = shown?.values ?? [];
  const [snapshot, advance] = useState(0);
  const review = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (shown?.values.length) review.current?.focus();
  }, [shown]);
  const action = useCreation<RowMade>(
    async (row, here) => {
      readAgain(row.path);
      if (action.alive.current) onClose();
      await onMade(row, shown?.title || stem(row.path), here);
    },
    (err) => {
      if (err.code === "notes.state_changed" && (err.detail as { what?: string } | undefined)?.what === "row")
        return changed();
      if (err.code === "notes.row_has_values") {
        advance((n) => n + 1);
        if (shown) display({ ...shown, values: (err.detail as { values: SeenValue[] }).values });
        return;
      }
      if (err.code === "notes.already_row") {
        const own = (err.detail as { database: string }).database;
        if (own === database.id || !own.trim()) {
          action.tell(own.trim() ? "이미 이 데이터베이스의 행입니다." : "이 노트에 devbox-row가 이미 있습니다.");
          return;
        }
      }
      action.tell(attachmentError(err));
    },
    !!query || !!chosen,
  );
  const { tell } = action;
  const changed = useCallback(() => {
    display(undefined);
    choose(undefined);
    setId("");
    tell("노트가 바뀌었습니다. 목록에서 다시 골라 주세요.");
    wait(true);
    void qc.invalidateQueries({ queryKey: ["search.notes"] }).finally(() => wait(false));
  }, [qc, tell]);
  const template = (path: string) => !!folder && path.startsWith(folder + "/");
  const loaded = useMemo(() => new Set(groups.flatMap((group) => group.rows.map((row) => row.path))), [groups]);
  const [other, setOther] = useState<Set<string>>(new Set());
  const { client, offline } = action;
  // A filtered or paginated view may omit a hit. Check just those paths, one at a time.
  useEffect(() => {
    setOther(new Set());
    if (!items || loaded.size >= total || offline || !templates.data) return;
    const controller = new AbortController();
    const { signal } = controller;
    void (async () => {
      for (const { path } of items) {
        if (signal.aborted) return;
        if (path === database.path || loaded.has(path) || (folder && path.startsWith(folder + "/"))) continue;
        try {
          const answer = await client.call("notes.row", { at: { by: "path", path } }, { signal });
          if (!signal.aborted && answer.database === database.id && answer.row?.path === path)
            setOther((previous) => new Set(previous).add(path));
        } catch {
          // Membership is a hint. The attach call checks again against the file.
        }
      }
    })();
    return () => controller.abort();
  }, [items, loaded, total, offline, templates.data, folder, client, database]);
  const known = (path: string) => loaded.has(path) || other.has(path);
  const missing = chosen && !items?.some((hit) => hit.path === chosen.path && hit.title === chosen.title);
  useEffect(() => {
    if (missing && !action.locked) changed();
  }, [missing, action.locked, changed]);
  const { id: databaseId, path: page, fieldsRev } = database;
  const { requireReview } = action;
  useEffect(() => {
    if (!chosen) return;
    const controller = new AbortController();
    const { path } = chosen;
    const database = { id: databaseId, path: page, fieldsRev };
    void client.call("notes.row_preview", { path, database }, { signal: controller.signal }).then(
      (note) => {
        if (controller.signal.aborted) return;
        if (!note.rev || note.path !== path) return changed();
        display({ ...note, database });
        setId(creationId(note.title || stem(path), "row"));
      },
      (error) => {
        if (controller.signal.aborted) return;
        if (error instanceof RpcError && error.code === "notes.state_changed") requireReview(true);
        tell(attachmentError(error));
      },
    );
    return () => controller.abort();
  }, [chosen, client, databaseId, page, fieldsRev, changed, tell, requireReview]);
  const locked =
    !shown ||
    missing ||
    refreshing ||
    action.needsReview ||
    !chosen ||
    !templates.data ||
    template(chosen.path) ||
    known(chosen.path) ||
    action.locked ||
    action.offline;
  const submit = () => {
    if (action.composing.current || !shown || locked || !validId(id)) return;
    const { path, rev } = shown;
    let current = id;
    const send = async () => {
      if ((await fileRevision(client, path)) !== rev) throw new RpcError("notes.state_changed", { what: "row" });
      return client.call("notes.row_attach", { path, id: current, database, seen, rev }, requestId());
    };
    void action.run(
      async () => {
        await settleNote(path);
        try {
          return await send();
        } catch (error) {
          const taken = error instanceof RpcError && collision(error);
          if (!taken || !validId(taken.free)) throw error;
          current = taken.free;
          setId(current);
          return send();
        }
      },
      async () => {
        const answer = await lookup(action.client.call("notes.row", { at: { by: "path", path } }));
        if (!answer?.row && !answer?.database && !answer?.problem) {
          if (rev === (await fileRevision(client, path))) return null;
          throw new RpcError("internal");
        }
        if (
          answer?.database !== database.id ||
          answer.problem ||
          answer.row?.path !== path ||
          answer.row.id !== current ||
          answer.row.problem
        )
          throw new RpcError("internal");
        return { path, id: current };
      },
    );
  };
  const select = (next?: NoteHit) => {
    if (action.locked) return;
    choose(next && { ...next });
    display(undefined);
    setId("");
    action.tell("");
  };
  return (
    <Dialog
      open
      title="기존 노트 추가"
      onOpenChange={(open) => {
        if (!open && !action.composing.current) onClose();
      }}
      footer={
        <>
          <Button onClick={onClose}>취소</Button>
          {!seen.length && (
            <Button variant="primary" aria-disabled={locked} onClick={submit}>
              추가
            </Button>
          )}
        </>
      }
    >
      <label className={s.field}>
        노트 찾기
        <input
          {...action.composition}
          readOnly={action.locked}
          value={query}
          onChange={(e) => {
            search(e.target.value);
            select();
          }}
        />
      </label>
      {(error || templates.error) && <p role="alert">{failure(error ?? templates.error)}</p>}
      <ul className={s.picker} aria-label="찾은 노트">
        {items
          ?.filter((item) => item.path !== database.path)
          .map((item) => {
            const reason = known(item.path)
              ? "이미 행입니다"
              : template(item.path)
                ? "템플릿은 행이 될 수 없습니다."
                : undefined;
            const disabled = refreshing || !!reason || action.locked || !templates.data;
            return (
              <li key={item.path}>
                <Button
                  aria-pressed={chosen?.path === item.path}
                  aria-disabled={disabled}
                  onClick={() => {
                    if (!disabled) select(item);
                  }}
                >
                  {visible(item.title || stem(item.path))} · {visible(item.path)} {reason}
                </Button>
              </li>
            );
          })}
      </ul>
      {truncated && <p>앞의 50개만 보입니다.</p>}
      {shown && (
        <p role="status" style={{ overflowWrap: "anywhere" }}>
          {visible(shown.title)} · {visible(shown.path)} · {shown.rev}
        </p>
      )}
      {seen.length > 0 && (
        <div ref={review} key={snapshot} tabIndex={-1} role="group" aria-label="이미 있는 값">
          <p>이 노트에 이미 있는 값입니다. 그대로 행의 값이 됩니다.</p>
          <ul>
            {seen.map((item) => {
              const field = fields.find((f) => f.key === item.key);
              return (
                <li key={item.key}>
                  {visible(field?.name ?? item.key)} · {visible(item.raw)} · {label(field, item)}
                </li>
              );
            })}
          </ul>
          <Button
            variant="primary"
            aria-disabled={locked}
            onKeyDown={(event) => {
              if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
            }}
            onClick={(event) => {
              if (event.detail <= 1) submit();
            }}
          >
            그대로 추가
          </Button>
        </div>
      )}
      {action.needsReview && refresh && (
        <Button
          aria-disabled={action.busy || action.offline}
          onClick={async () => {
            if (await action.review(refresh)) select(chosen);
          }}
        >
          새 정의 확인
        </Button>
      )}
      {action.message && <p role="alert">{action.message}</p>}
      {action.unsure && (
        <Button aria-disabled={action.busy || action.offline} onClick={() => void action.run()}>
          다시 확인
        </Button>
      )}
    </Dialog>
  );
}
