import { useEffect, useRef, useState } from "react";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { sendToNote, useSendToNote } from "../../notes/sendToNote";
import type { AgentTask } from "../model";
import { Fields } from "./Fields";
import { type Choices, type Mode, RecordProblem } from "./model";
import { type Preview, prepare } from "./prepare";
import s from "./Records.module.css";
import { type Menu, menuFor } from "./read";

const initial = (): Choices => ({
  name: "",
  instruction: "none",
  includeTerminalQuotes: false,
  answer: false,
  evidence: false,
  failures: false,
  memo: "",
  profile: false,
  criteria: false,
});

function Review({
  value,
  mode,
  confirmed,
  confirm,
}: {
  value: Preview;
  mode: Mode;
  confirmed: boolean;
  confirm(next: boolean): void;
}) {
  return (
    <>
      {value.masked && <p role="status">비밀 값을 가렸습니다.</p>}
      <p>표시된 내용에 민감한 정보가 남아 있는지 확인하세요.</p>
      <section className={s.preview} aria-label={mode === "recipe" ? "구성 미리보기" : "기록 미리보기"}>
        {value.text}
      </section>
      {value.warnings.map((text) => (
        <p key={text}>{text}</p>
      ))}
      {value.warnings.length > 0 && (
        <label>
          <input type="checkbox" checked={confirmed} onChange={(e) => confirm(e.target.checked)} /> 확인이 필요한 내용을
          검토했습니다
        </label>
      )}
    </>
  );
}

function RecordDialog({ task, mode, close }: { task: AgentTask; mode: Mode; close(): void }) {
  const { client, qc, state, generation } = useRpcSession();
  const [original] = useState(task);
  const [id] = useState(() => crypto.randomUUID());
  const [choices, setChoices] = useState(initial);
  const [menu, setMenu] = useState<Menu>();
  const [refresh, setRefresh] = useState(0);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [preview, setPreview] = useState<Preview>();
  const [confirmed, confirm] = useState(false);
  const saving = useRpcMutation("agents.save_bundle");
  const request = useRef<AbortController | null>(null);
  const working = useRef(false);
  const handoff = useRef(false);
  const recipe = mode === "recipe";
  const ready = state === "ready";

  // Reconnects and explicit refreshes keep the reader's notes, not the prior
  // selection of a possibly changed run or collection of excerpts.
  useEffect(() => {
    void generation;
    void refresh;
    setPreview(undefined);
    confirm(false);
    setMenu(undefined);
    setBusy(false);
    working.current = false;
    if (!ready) return;
    const current = new AbortController();
    request.current = current;
    void menuFor(client, original, current.signal, recipe).then((data) => {
      if (current.signal.aborted) return;
      setMenu(data);
      setChoices(({ name, memo }) => ({ ...initial(), name, memo }));
    });
    return () => current.abort();
  }, [client, original, ready, generation, refresh, recipe]);

  const proceed = async () => {
    const signal = request.current?.signal;
    if (!ready || !menu || !signal || signal.aborted || working.current || saving.isPending || composing()) return;
    if (preview?.warnings.length && !confirmed) return;
    if (preview && !recipe && useSendToNote.getState().parcel) {
      setProblem("먼저 열어 둔 노트로 보내기 창을 마친 뒤 다시 누르세요.");
      return;
    }
    const connection = client.welcomeCount;
    working.current = true;
    setBusy(true);
    setProblem("");
    let savingBundle = false;
    try {
      const next = await prepare(client, original, choices, mode, id, signal);
      if (signal.aborted || client.state !== "ready" || connection !== client.welcomeCount) return;
      if (!preview || JSON.stringify(preview) !== JSON.stringify(next)) {
        if (preview) setProblem("기록이나 선택한 내용이 바뀌었습니다. 새 미리보기를 확인하세요.");
        setPreview(next);
        confirm(false);
        return;
      }
      if (next.bundle) {
        savingBundle = true;
        await saving.mutateAsync(next.bundle);
        void qc.invalidateQueries({ queryKey: ["agents.bundles"] });
        if (signal.aborted) return;
        useToasts.getState().push({ tone: "ok", title: "작업 구성을 참고 자료에 저장했습니다." });
      } else {
        if (useSendToNote.getState().parcel) {
          setProblem("먼저 열어 둔 노트로 보내기 창을 마친 뒤 다시 누르세요.");
          return;
        }
        handoff.current = true;
        sendToNote({ text: next.text, sources: Promise.resolve(next.links) });
      }
      close();
    } catch (error) {
      if (signal.aborted) return;
      if (!savingBundle) setPreview(undefined);
      confirm(false);
      setProblem(
        error instanceof RecordProblem
          ? error.message
          : savingBundle
            ? "저장 결과를 확인하지 못했습니다. 참고 자료 목록을 먼저 확인하세요."
            : "내용을 확인하지 못했습니다. 연결과 비밀 잠금 상태를 확인하세요.",
      );
    } finally {
      if (!signal.aborted) {
        working.current = false;
        setBusy(false);
      }
    }
  };
  const pending = saving.isPending || busy;
  return (
    <Dialog
      open
      title={recipe ? "작업 구성 저장" : "개발 기록"}
      width={620}
      onOpenChange={(open) => {
        if (!open && !saving.isPending && !choices.memo && !choices.name && !composing()) close();
      }}
      onCloseAutoFocus={(e) => {
        if (handoff.current) e.preventDefault();
      }}
      footer={
        <div className={s.actions}>
          <Button disabled={saving.isPending} onClick={close}>
            닫기
          </Button>
          {preview && (
            <Button
              disabled={pending}
              onClick={() => {
                setPreview(undefined);
                setProblem("");
                confirm(false);
              }}
            >
              다시 선택
            </Button>
          )}
          <Button
            variant="primary"
            disabled={
              !ready ||
              !menu ||
              pending ||
              (!!preview?.warnings.length && !confirmed) ||
              (recipe && (!choices.name.trim() || choices.instruction === "none"))
            }
            onClick={() => void proceed()}
          >
            {preview ? (recipe ? "구성 저장" : "노트로 보내기") : "미리보기"}
          </Button>
        </div>
      }
    >
      {problem && <p role="alert">{problem}</p>}
      {!ready ? (
        <p role="status">다시 연결한 뒤 확인하세요.</p>
      ) : !menu ? (
        <p role="status">선택할 목록을 읽는 중…</p>
      ) : preview ? (
        <Review value={preview} mode={mode} confirmed={confirmed} confirm={confirm} />
      ) : (
        <Fields
          choices={choices}
          task={original}
          menu={menu}
          mode={mode}
          disabled={pending}
          change={(patch) => {
            setChoices({ ...choices, ...patch });
            setProblem("");
          }}
          reload={() => {
            setProblem("");
            setRefresh(refresh + 1);
          }}
        />
      )}
      {pending && (
        <p role="status">{saving.isPending ? "구성을 저장하는 중…" : "선택한 내용과 비밀 값을 확인하는 중…"}</p>
      )}
    </Dialog>
  );
}

/** Nothing is fetched for either action while the task header stands alone. */
export function Records({ task }: { task: AgentTask }) {
  const [mode, setMode] = useState<Mode>();
  return (
    <>
      <Button size="sm" onClick={() => setMode("record")}>
        개발 기록
      </Button>
      <Button size="sm" onClick={() => setMode("recipe")}>
        작업 구성 저장
      </Button>
      {mode && <RecordDialog key={task.id} task={task} mode={mode} close={() => setMode(undefined)} />}
    </>
  );
}
