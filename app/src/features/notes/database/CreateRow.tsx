import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { RowMade, ShownDatabase } from "../../../rpc/gen/rpc";
import { Button, Dialog } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { titleProblem } from "../notePaths";
import s from "../notes.module.css";
import { collision, failure, lookup, requestId, type Taken, useCreation } from "./creation";
import { creationId, freeId, validId } from "./ids";

export interface RowActionProps {
  database: ShownDatabase;
  refresh?(): Promise<boolean>;
  onClose(): void;
  onMade(row: RowMade, title: string, here: () => boolean): Promise<void>;
}
export function CreateRow({ database, onClose, onMade, refresh }: RowActionProps) {
  const [title, write] = useState("");
  const [id, setId] = useState("");
  const [taken, offer] = useState<Taken>();
  const action = useCreation<RowMade | { taken: Taken } | { possible: string }>(
    async (result, here) => {
      if ("possible" in result) {
        action.tell(
          "같은 제목과 ID의 행이 있습니다. 이 요청으로 만들었는지 확인해 주세요: " + visible(result.possible),
        );
        return;
      }
      if ("taken" in result) {
        offer(result.taken);
        return;
      }
      if (action.alive.current) onClose();
      await onMade(result, title.trim(), here);
    },
    (error) => {
      const conflict = collision(error);
      if (conflict) offer(conflict);
      else action.tell(failure(error));
    },
    !!title,
    true,
  );
  const problem = titleProblem(title);
  const submit = (wanted: string) => {
    if (
      action.needsReview ||
      action.composing.current ||
      problem ||
      !validId(wanted) ||
      action.locked ||
      action.offline
    )
      return;
    offer(undefined);
    const name = title.trim();
    let current = wanted;
    let conflict: Taken | undefined;
    const intent = () => ({ name, id: current, key: JSON.stringify([database.id, name, current]) });
    const check = async () => {
      const found = await lookup(
        action.client.call("notes.row", { at: { by: "id", database: database.id, id: current } }),
      );
      if (!found?.row) return null;
      const { row } = found;
      if (found.database !== database.id || row.id !== current || row.problem) throw new RpcError("internal");
      return row.title === name &&
        row.path.slice(0, row.path.lastIndexOf("/") + 1) === database.path.slice(0, database.path.lastIndexOf("/") + 1)
        ? { possible: row.path }
        : { taken: conflict ?? { path: row.path, free: freeId(current, "row", new Set([current])) } };
    };
    const send = () => action.client.call("notes.row_create", { database, title: name, id: current }, requestId());
    void action.run(
      async () => {
        try {
          return await send();
        } catch (error) {
          if (!(error instanceof RpcError)) throw error;
          conflict = collision(error);
          if (!conflict || !validId(conflict.free)) throw error;
          // Only the first definitive refusal authorizes choosing a new ID automatically.
          if (action.lost.current?.key === intent().key) throw error;
          current = conflict.free;
          conflict = undefined;
          setId(current);
          return send();
        }
      },
      check,
      intent,
    );
  };
  return (
    <Dialog
      open
      title="새 행"
      onOpenChange={(open) => {
        if (!open && !action.composing.current) onClose();
      }}
      footer={
        <>
          <Button onClick={onClose}>취소</Button>
          <Button
            variant="primary"
            aria-disabled={!!problem || !!taken || action.needsReview || action.locked || action.offline}
            onClick={() => {
              if (!taken) submit(id);
            }}
          >
            만들기
          </Button>
        </>
      }
    >
      <form
        {...action.composition}
        className={s.newNote}
        onSubmit={(e) => {
          e.preventDefault();
          if (!taken) submit(id);
        }}
      >
        <label className={s.field}>
          제목
          <input
            value={title}
            readOnly={action.locked}
            onChange={(e) => {
              const text = e.target.value;
              write(text);
              const checked = action.lost.current;
              setId(checked?.name === text.trim() ? checked.id : creationId(text, "row"));
              offer(undefined);
              action.tell("");
            }}
          />
        </label>
        {title && problem && <span className={s.problem}>{problem}</span>}
        {taken && (
          <div role="alert">
            이미 쓰는 ID입니다: {visible(taken.path)}
            <Button
              aria-disabled={action.locked || action.offline}
              onClick={() => {
                if (!action.offline && !action.locked) {
                  setId(taken.free);
                  submit(taken.free);
                }
              }}
            >
              새 ID로 만들기
            </Button>
          </div>
        )}
        {action.message && <p role="alert">{action.message}</p>}
        {action.needsReview && refresh && (
          <Button aria-disabled={action.busy || action.offline} onClick={() => void action.review(refresh)}>
            새 정의 확인
          </Button>
        )}
        {action.unsure && (
          <Button aria-disabled={action.busy || action.offline} onClick={() => void action.run()}>
            다시 확인
          </Button>
        )}
      </form>
    </Dialog>
  );
}
