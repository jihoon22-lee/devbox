import { useEffect, useRef, useState } from "react";
import type { Field, RowMade, ShownDatabase } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, useToasts } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { AttachNote } from "./AttachNote";
import { CreateRow } from "./CreateRow";
import type { Goal } from "./newTitle";
import type { Loaded } from "./useDatabase";

interface Props {
  onOpen(path: string): void;
  loaded?: Loaded;
  blocked: boolean;
  loading: boolean;
  reload(): Promise<Loaded | null>;
  more(option: string | null): void;
  select(goal?: Goal): void;
}
interface Pending {
  onOpen: Props["onOpen"];
  row: RowMade;
  title: string;
  here: () => boolean;
  attached: boolean;
  view: string | null;
}
function announce({ row, title, attached, onOpen }: Pending, hidden = false) {
  useToasts.getState().push({
    tone: "info",
    title:
      `‘${visible(title)}’을 ${attached ? "추가했습니다." : "만들었습니다."}` +
      (hidden ? " 이 보기의 필터에 맞지 않아 보이지 않습니다." : ""),
    action: { label: "노트 열기", run: () => onOpen(row.path) },
  });
}

export function RowActions({ onOpen, loaded, blocked, loading, reload, more, select }: Props) {
  const { state } = useRpcSession();
  const [dialog, open] = useState<{ database: ShownDatabase; fields: Field[]; attached: boolean }>();
  const [pending, setPending] = useState<Pending>();
  const active = useRef(true);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const answer = loaded?.answer;
  const definition = answer?.definition;
  // A refresh keeps the previous fields visible. Row dialogs pin their opening revision.
  const locked = loading || blocked || state !== "ready" || !definition || !!answer?.problem;
  const start = (attached: boolean) => {
    if (locked || !answer || !definition) return;
    open({
      attached,
      fields: definition.fields,
      database: { path: answer.path, id: definition.id, fieldsRev: definition.fieldsRev },
    });
  };
  useEffect(() => {
    if (!pending || loading) return;
    const groups = loaded?.groups ?? [];
    const found = groups.some((g) => g.rows.some((r) => r.path === pending.row.path && r.id === pending.row.id));
    const next = groups.find((g) => g.more);
    const same = !!answer && !locked && answer.view === pending.view;
    if (same && next && !found && pending.here()) {
      more(next.option);
      return;
    }
    if (found && same && pending.here()) select({ ...pending.row, here: pending.here });
    const filtered = answer?.definition?.views.find((v) => v.id === pending.view)?.filters.length;
    announce(pending, same && !next && !found && !!filtered);
    setPending(undefined);
  }, [pending, loading, loaded, answer, locked, more, select]);
  const onMade = async (row: RowMade, title: string, here: () => boolean) => {
    const pending = { onOpen, row, title, here, attached: !!dialog?.attached, view: answer?.view ?? null };
    const fresh = active.current ? await reload() : null;
    if (!fresh || !active.current) announce(pending);
    else setPending(pending);
  };
  const refresh = async () => {
    if (!dialog) return false;
    const next = (await reload())?.answer;
    if (
      !next?.definition ||
      next.problem ||
      next.path !== dialog.database.path ||
      next.id !== dialog.database.id ||
      next.definition.id !== dialog.database.id
    )
      return false;
    const { fields, fieldsRev } = next.definition;
    open((current) =>
      current === dialog ? { ...current, fields, database: { ...current.database, fieldsRev } } : current,
    );
    return true;
  };
  const props = dialog && { refresh, database: dialog.database, onClose: () => open(undefined), onMade };
  return (
    <>
      <Button size="sm" aria-disabled={locked} onClick={() => start(false)}>
        새 행
      </Button>
      <Button size="sm" aria-disabled={locked} onClick={() => start(true)}>
        기존 노트 추가…
      </Button>
      {props &&
        (dialog.attached ? (
          <AttachNote {...props} total={answer?.total ?? 0} fields={dialog.fields} groups={loaded?.groups ?? []} />
        ) : (
          <CreateRow {...props} />
        ))}
    </>
  );
}
