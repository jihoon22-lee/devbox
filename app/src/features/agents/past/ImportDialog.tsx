import { useRef, useState } from "react";
import type { ImportCandidate, ImportCandidates, ImportRefusal } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { FolderDialog } from "../../folders/FolderDialog";
import { absoluteFolder, FolderProblem } from "../../terminal/newTerminal";
import agents from "../Agents.module.css";
import { asRpcError } from "../chat/submission";
import { numbered, shown } from "../chat/unseen";
import { closedText, inOneLine } from "../history/historyText";
import { AloneDialog } from "./AloneDialog";
import { importText, toolName } from "./carryText";
import s from "./Past.module.css";

function refusal(error: unknown, tool: string) {
  if (error instanceof FolderProblem) return error.message;
  const failure = asRpcError(error);
  return failure.code === "agents.import_refused"
    ? importText((failure.detail as { reason: ImportRefusal }).reason, tool)
    : shown(messageText(failure.code, failure.detail, failure.diagnosticId));
}

function Candidates({
  items,
  selected,
  busy,
  onPick,
}: {
  items: ImportCandidate[];
  selected: string;
  busy: boolean;
  onPick(item: ImportCandidate): void;
}) {
  return (
    <div className={s.rows}>
      {items.map((item) => {
        const { id, title, updatedMs, task } = item;
        return (
          <Button
            key={id}
            aria-disabled={busy || undefined}
            aria-pressed={task ? undefined : selected === id}
            onClick={() => onPick(item)}
          >
            {inOneLine(title) || "제목 없음"} · {updatedMs === null ? "시각을 알 수 없음" : closedText(updatedMs)} ·{" "}
            {shown([...id].slice(0, 8).join(""))}
            {task && " · Devbox에 있음"}
          </Button>
        );
      })}
    </div>
  );
}

const showTask = (id: string) => void openTarget({ kind: "agent", id });
export function ImportDialog({ onClose, onOpen = showTask }: { onClose(): void; onOpen?(id: string): void }) {
  const { client, state } = useRpcSession();
  const profiles = useRpcQuery("agents.profiles", {});
  const [picked, setPicked] = useState<string>();
  const profile = picked === undefined ? profiles.data?.items[0] : profiles.data?.items.find((p) => p.id === picked);
  const tool = profile ? toolName(profile.hooks === "none" ? profile.label : profile.hooks) : "";
  const [folder, setFolder] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [asking, setAsking] = useState(false);
  const [answer, setAnswer] = useState<Exclude<ImportCandidates, { state: "no" }>>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<{ text: string; cursor?: string; signIn?: boolean }>();
  const [failed, setFailed] = useState("");
  const [selected, setSelected] = useState("");
  const [typed, setTyped] = useState("");
  const [confirm, setConfirm] = useState(false);
  const read = useRpcMutation("agents.import_session");
  const sending = useRef(false);
  const ime = useRef(false);
  const question = useRef(0);
  const directory = useRef("");
  const requestId = useRef<string>(undefined);
  const conversation = typed.trim() || selected;
  const list = answer?.state === "list" ? answer : undefined;
  const alone = !!list?.alone || profile?.hooks === "antigravity";
  const writing = () => ime.current || composing();
  const reset = () => {
    question.current++;
    setAsking(false);
    setAnswer(undefined);
    setSelected("");
    setTyped("");
    setProblem(undefined);
    setFailed("");
    requestId.current = undefined;
  };
  const close = () => {
    if (sending.current || writing()) return;
    question.current++;
    onClose();
  };
  const open = (id: string) => {
    close();
    onOpen(id);
  };
  const blocked = !profile || !folder.trim() || state !== "ready" || busy || asking;
  const find = async (cursor?: string) => {
    if (!profile || blocked || writing()) return;
    if (!cursor) reset();
    setPicked(profile.id);
    const mine = ++question.current;
    setAsking(true);
    setProblem(undefined);
    setFailed("");
    try {
      const path = cursor ? directory.current : await absoluteFolder(client, folder.trim());
      if (mine !== question.current) return;
      const page = await client.call("agents.import_candidates", {
        profile: profile.id,
        folder: path,
        ...(cursor && { cursor }),
      });
      if (mine !== question.current) return;
      if (page.state === "no") {
        setProblem({ text: importText(page.reason, tool), cursor, signIn: page.reason === "signIn" });
        return;
      }
      directory.current = path;
      if (cursor && list && page.state === "list") {
        const rows = new Map([...list.items, ...page.items].map((item) => [item.id, item]));
        setAnswer({ ...page, items: [...rows.values()], alone: list.alone || page.alone });
      } else {
        setAnswer(page);
        setSelected("");
      }
    } catch (error) {
      if (mine === question.current) setProblem({ text: refusal(error, tool), cursor });
    } finally {
      if (mine === question.current) setAsking(false);
    }
  };
  const take = async (agreed = false) => {
    if (blocked || !answer || !profile || !conversation || writing() || sending.current) return;
    if (alone && !agreed) return setConfirm(true);
    sending.current = true;
    setBusy(true);
    setFailed("");
    try {
      const reply = await read.mutateAsync({
        profile: profile.id,
        folder: directory.current,
        conversation,
        projectId: null,
        requestId: (requestId.current ??= crypto.randomUUID()),
        ...(agreed && { alone: true }),
      });
      sending.current = false;
      if (reply.existing) useToasts.getState().push({ tone: "info", title: "이미 가져온 대화를 열었습니다." });
      open(reply.task.id);
    } catch (error) {
      if (!agreed && asRpcError(error).code === "agents.confirm_alone") setConfirm(true);
      else setFailed(refusal(error, tool));
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const browse = async (path: string) => {
    try {
      const absolute = await absoluteFolder(client, path.trim());
      reset();
      setFolder(absolute);
      setChoosing(false);
    } catch (error) {
      return refusal(error, tool);
    }
  };
  return (
    <>
      <Dialog
        open
        title="대화 가져오기"
        width={540}
        onOpenChange={close}
        footer={
          <>
            <Button aria-disabled={busy || undefined} onClick={close}>
              닫기
            </Button>
            {answer && (
              <Button
                variant="primary"
                aria-disabled={blocked || !conversation || undefined}
                onClick={() => void take()}
              >
                {busy
                  ? "가져오는 중…"
                  : failed
                    ? failed === importText("signIn", tool)
                      ? "다시 확인"
                      : "다시 시도"
                    : "가져오기"}
              </Button>
            )}
          </>
        }
      >
        <div
          className={agents.form}
          onPointerDownCapture={(event) => {
            if (writing()) event.preventDefault();
          }}
          onCompositionStart={() => {
            ime.current = true;
          }}
          onCompositionEnd={() => {
            ime.current = false;
          }}
        >
          <p>
            {alone
              ? "목록은 읽기만 합니다. 고른 대화는 확인을 받은 뒤에 읽습니다."
              : "읽기만 합니다. 원래 대화는 바뀌지 않습니다."}
          </p>
          <p>다른 곳에서 지금 쓰고 있는지는 알 수 없습니다. 이어서 하기 전에 한 번 묻습니다.</p>
          <label className={agents.field}>
            도구
            <select
              className={agents.control}
              value={profile?.id ?? ""}
              aria-disabled={busy || undefined}
              onChange={(e) => {
                if (!busy && !writing()) {
                  reset();
                  setPicked(e.target.value);
                }
              }}
            >
              {!profile && <option value="">도구 선택</option>}
              {profiles.data?.items.map((p) => (
                <option key={p.id} value={p.id}>
                  {shown(p.label)}
                </option>
              ))}
            </select>
          </label>
          {profiles.error ? (
            <p role="alert">
              도구를 읽지 못했습니다.{" "}
              <Button
                aria-disabled={profiles.isFetching || undefined}
                onClick={() => !profiles.isFetching && void profiles.refetch()}
              >
                다시 시도
              </Button>
            </p>
          ) : (
            !profile && <p>{profiles.data ? "도구를 찾을 수 없습니다." : "도구를 확인하는 중…"}</p>
          )}
          <label className={agents.field}>
            폴더
            <input
              readOnly={busy}
              value={folder}
              onChange={(e) => {
                reset();
                setFolder(e.target.value);
              }}
            />
          </label>
          {numbered(folder) !== folder && <p>{numbered(folder)}</p>}
          <div>
            <Button aria-disabled={busy || undefined} onClick={() => !busy && !writing() && setChoosing(true)}>
              폴더 바꾸기
            </Button>
            <Button aria-disabled={blocked || undefined} onClick={() => void find()}>
              찾기
            </Button>
          </div>
          {state !== "ready" ? <p>연결된 뒤에 찾을 수 있습니다.</p> : !folder.trim() && <p>폴더를 선택해 주세요.</p>}
          {profile?.hooks === "antigravity" && <p>Antigravity 앱과 편집기의 대화는 나오지 않습니다.</p>}
          {asking && <p role="status">찾는 중…</p>}
          {problem && (
            <p role="alert">
              {problem.text}{" "}
              <Button aria-disabled={blocked || undefined} onClick={() => void find(problem.cursor)}>
                {problem.signIn ? "다시 확인" : "다시 시도"}
              </Button>
            </p>
          )}
          {answer?.state === "byId" && <p>{tool}는 대화 목록을 알려 주지 않습니다. 대화 ID 전체를 넣으세요.</p>}
          {list && (
            <>
              {!list.items.length && !list.next && <p>이 폴더에서 한 {tool} 대화가 없습니다.</p>}
              <Candidates
                items={list.items}
                selected={selected}
                busy={busy}
                onPick={({ task, id }) => {
                  if (busy || writing()) return;
                  if (task) return open(task.id);
                  setSelected(id);
                  setTyped("");
                  setFailed("");
                  requestId.current = undefined;
                }}
              />
              {list.next && (
                <Button aria-disabled={blocked || undefined} onClick={() => void find(list.next!)}>
                  더 보기
                </Button>
              )}
            </>
          )}
          {answer && (
            <>
              <label className={agents.field}>
                대화 ID
                <input
                  readOnly={busy}
                  value={typed}
                  onChange={(e) => {
                    setTyped(e.target.value);
                    setSelected("");
                    setFailed("");
                    requestId.current = undefined;
                  }}
                />
              </label>
              {shown(typed) !== typed && <p>{shown(typed)}</p>}
              {!conversation && list && <p>대화를 고르거나 대화 ID 전체를 넣으세요.</p>}
            </>
          )}
          {failed && <p role="alert">{failed}</p>}
        </div>
      </Dialog>
      {choosing && (
        <FolderDialog
          title="폴더 선택"
          confirmLabel="선택"
          showPath={numbered}
          initial={folder || "~"}
          onSubmit={browse}
          onClose={() => setChoosing(false)}
        />
      )}
      {confirm && (
        <AloneDialog
          reading
          tool="antigravity"
          onAnswer={(yes) => {
            setConfirm(false);
            if (yes) void take(true);
          }}
        />
      )}
    </>
  );
}
