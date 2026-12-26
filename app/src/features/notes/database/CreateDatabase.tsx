import { useMemo, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { DatabaseCreated } from "../../../rpc/gen/rpc";
import { Button, Dialog } from "../../../ui";
import { openTarget, requestFocus } from "../../../workbench/open";
import { targetKey } from "../../../workbench/target";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { noteTarget, titleProblem } from "../notePaths";
import s from "../notes.module.css";
import { useNoteViews } from "../noteViews";
import { treeRows } from "../treeRows";
import { useNoteTree } from "../useNoteTree";
import { collision, failure, lookup, requestId, type Taken, useCreation } from "./creation";
import { creationId, freeId, validId } from "./ids";
import { closingDatabase } from "./rowChanges";

function Folder({ value, locked, choose }: { value: string; locked: boolean; choose(value: string): void }) {
  const tree = useNoteTree();
  const items = tree.data?.items;
  const folders = useMemo(
    () => treeRows(items ?? [], new Set()).flatMap((row) => (row.dir ? [row.path] : [])),
    [items],
  );
  return (
    <label className={s.field}>
      폴더
      <select
        aria-disabled={locked}
        value={value}
        onChange={(event) => {
          if (!locked) choose(event.target.value);
        }}
      >
        <option value="">보관함</option>
        {value && !folders.includes(value) && <option value={value}>{visible(value)}</option>}
        {folders.map((path) => (
          <option key={path} value={path}>
            {visible(path)}
          </option>
        ))}
      </select>
    </label>
  );
}
type Props = { onClose(): void; onOpened?(): void } & (
  | { folder: string; insert?: never; name?: never }
  | { folder?: never; name: string; insert(id: string): boolean | (() => void) }
);

export function CreateDatabase(props: Props) {
  const [folder, choose] = useState(props.folder ?? "");
  const [name, write] = useState(props.name ?? "");
  const [edited, edit] = useState<string>();
  const [taken, offer] = useState<Taken>();
  const [looking, look] = useState(false);
  const checking = useRef(false);
  const opened = useRef<string>(undefined);
  const enter = useRef<() => void>(undefined);
  const action = useCreation<DatabaseCreated | { candidate: string; matches: boolean }>(
    (result, here) => {
      if ("candidate" in result) {
        action.tell(
          (result.matches
            ? "같은 이름과 ID의 페이지가 있습니다. 이 요청으로 만들었는지 확인해 주세요: "
            : "이미 쓰는 ID입니다: ") + visible(result.candidate),
        );
        return;
      }
      const { path } = result;
      const front = here();
      useNoteViews.getState().settle(path, true);
      openTarget(noteTarget(path), front ? {} : { show: "behind" });
      if (front) {
        opened.current = path;
        props.onOpened?.();
      }
      if (action.alive.current) props.onClose();
    },
    (error) => {
      const conflict = collision(error);
      if (conflict) offer(conflict);
      else action.tell(failure(error));
    },
    looking || edited !== undefined || name !== (props.name ?? "") || folder !== (props.folder ?? ""),
  );
  const { client } = action;
  const id = edited ?? creationId(name, "db");
  const problem = titleProblem(name);
  const locked = action.locked || looking;
  const blocked = locked || action.offline || !!problem || !validId(id) || !!taken;
  const find = async (wanted = id) => {
    const answer = await lookup(
      client.call("notes.database_view", { at: { by: "id", id: wanted }, view: null, cursor: null }),
    );
    if (!answer) return null;
    if (answer.id !== wanted) throw new RpcError("internal");
    return answer;
  };
  const submit = async () => {
    if (closingDatabase() || blocked || checking.current || action.composing.current) return;
    if (!props.insert)
      return action.run(
        () => client.call("notes.database_create", { folder, name: name.trim(), id }, requestId()),
        async () => {
          const page = await find();
          if (!page) return null;
          const parent = page.path.slice(0, Math.max(0, page.path.lastIndexOf("/")));
          return {
            candidate: page.path,
            matches: !page.problem && page.definition?.id === id && page.title === name.trim() && parent === folder,
          };
        },
      );
    checking.current = true;
    look(true);
    action.tell("");
    try {
      const answer = await find();
      if (!action.alive.current) return;
      if (answer) {
        const used = new Set([id]);
        while (action.alive.current) {
          const free = freeId(id, "db", used);
          if (!(await find(free))) {
            if (action.alive.current) offer({ path: answer.path, free });
            break;
          }
          used.add(free);
        }
      } else {
        if (closingDatabase()) return;
        const inserted = props.insert(id);
        if (!inserted) action.tell("그 자리에 넣을 수 없습니다. 창을 닫고 다시 해 주세요.");
        else {
          if (typeof inserted === "function") enter.current = inserted;
          props.onClose();
        }
      }
    } catch (error) {
      action.tell(failure(error));
    } finally {
      checking.current = false;
      look(false);
    }
  };
  const clear = () => {
    offer(undefined);
    action.tell("");
  };
  return (
    <Dialog
      open
      title="새 데이터베이스"
      onOpenChange={(open) => {
        if (!open && !action.composing.current) props.onClose();
      }}
      onCloseAutoFocus={(event) => {
        if (enter.current) {
          event.preventDefault();
          enter.current();
          enter.current = undefined;
        } else if (opened.current) {
          event.preventDefault();
          requestFocus(targetKey(noteTarget(opened.current)));
        }
      }}
      footer={
        <>
          <Button onClick={props.onClose}>취소</Button>
          <Button variant="primary" aria-disabled={blocked} onClick={() => void submit()}>
            {props.insert ? "넣기" : "만들기"}
          </Button>
        </>
      }
    >
      <form
        {...action.composition}
        onKeyDown={(e) => {
          if (
            e.key !== "Enter" ||
            !(e.target instanceof HTMLInputElement) ||
            e.nativeEvent.isComposing ||
            e.keyCode === 229 ||
            action.composing.current
          )
            return;
          e.preventDefault();
          void submit();
        }}
        className={s.newNote}
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <label className={s.field}>
          이름
          <input
            readOnly={locked}
            value={name}
            onChange={(e) => {
              write(e.target.value);
              clear();
            }}
          />
        </label>
        {name && problem && <span className={s.problem}>{problem}</span>}
        {!props.insert && (
          <Folder
            value={folder}
            locked={locked}
            choose={(value) => {
              choose(value);
              clear();
            }}
          />
        )}
        <label className={s.field}>
          ID
          <input
            readOnly={locked}
            value={id}
            spellCheck={false}
            aria-invalid={!validId(id)}
            onChange={(e) => {
              edit(e.target.value);
              clear();
            }}
          />
        </label>
        {!validId(id) && (
          <p role="alert">ID는 글자나 숫자로 시작하고 글자, 숫자, 하이픈, 밑줄로 64자까지 적을 수 있습니다.</p>
        )}
        {taken && (
          <div role="alert">
            이미 쓰는 ID입니다: {visible(taken.path)}
            <Button
              onClick={() => {
                edit(taken.free);
                clear();
              }}
            >
              ‘{visible(taken.free)}’ 쓰기
            </Button>
          </div>
        )}
        <p>만든 뒤에는 ID를 바꿀 수 없습니다.</p>
        {action.message && <p role="alert">{action.message}</p>}
        {action.unsure && (
          <Button aria-disabled={action.busy || action.offline} onClick={() => void action.run()}>
            다시 확인
          </Button>
        )}
      </form>
    </Dialog>
  );
}
