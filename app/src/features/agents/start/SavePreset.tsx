import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useId, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { AgentPreset, ChatSupport, ToolProfile } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { Button, ConfirmDialog, Dialog } from "../../../ui";
import s from "../Agents.module.css";
import { type StartValues, startText } from "./chatMode";

/** Why a name cannot be saved. The daemon has the same rules. */
function nameProblem(name: string): string | undefined {
  if (/[\x00-\x1f\x7f-\x9f]/.test(name)) return "이름에 제어 문자가 있습니다. 이름을 지우고 다시 입력해 주세요.";
  if (!name.trim()) return "이름을 적으면 저장할 수 있습니다.";
  return [...name.trim()].length > 60 ? "이름을 60자 이내로 줄여 주세요." : undefined;
}

/** The daemon compares the names this way: capital letters only of the Latin alphabet. */
const folded = (name: string) => name.trim().replace(/[A-Z]/g, (letter) => letter.toLowerCase());
const sameName = (items: AgentPreset[] | undefined, name: string) =>
  items?.find((item) => folded(item.name) === folded(name));

/** Tells what a start profile holds. The names of the values are those the tool has told so far: it is not asked. */
export function useStartText(profiles: ToolProfile[] | undefined): (values: StartValues) => string {
  const qc = useQueryClient();
  return (values) => {
    const { profile } = values;
    return startText(values, profiles, qc.getQueryData<ChatSupport>(["agents.capabilities", { profile }]));
  };
}

/** Asks for the name of a start profile. What is typed stays after a refusal. */
export function PresetName({
  title,
  confirm,
  initial = "",
  busy,
  problem,
  onSubmit,
  onClose,
  children,
}: {
  title: string;
  confirm: string;
  initial?: string;
  /** The name is on its way: it stays as it is, and so does the dialog. */
  busy: boolean;
  /** What the daemon said. */
  problem?: RpcError;
  onSubmit(name: string): void;
  onClose(): void;
  children?: ReactNode;
}) {
  const id = useId();
  const [name, setName] = useState(initial);
  const composing = useRef(false);
  const wrong = nameProblem(name);
  const submit = () => {
    if (!busy && !wrong) onSubmit(name.trim());
  };
  const close = () => {
    if (!busy) onClose();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={title}
      footer={
        <>
          <Button aria-disabled={busy || undefined} onClick={close}>
            취소
          </Button>
          <Button
            variant="primary"
            aria-disabled={busy || !!wrong || undefined}
            aria-describedby={wrong ? `${id}-why` : undefined}
            onClick={submit}
          >
            {busy ? "저장 중…" : confirm}
          </Button>
        </>
      }
    >
      <form
        className={s.form}
        onSubmit={(event) => {
          event.preventDefault();
          // The Enter that ends a syllable is not the one that saves.
          if (!composing.current) submit();
        }}
      >
        <div className={s.field}>
          <label htmlFor={`${id}-name`}>이름</label>
          <input
            id={`${id}-name`}
            value={name}
            readOnly={busy}
            spellCheck={false}
            aria-describedby={wrong ? `${id}-why` : undefined}
            onChange={(event) => setName(event.target.value)}
            onCompositionStart={() => {
              composing.current = true;
            }}
            onCompositionEnd={() => {
              composing.current = false;
            }}
          />
          {wrong && (
            <p id={`${id}-why`} className={name.trim() ? s.problem : s.muted}>
              {wrong}
            </p>
          )}
        </div>
        {children}
        {problem && !busy && <p role="alert">{messageText(problem.code, problem.detail, problem.diagnosticId)}</p>}
      </form>
    </Dialog>
  );
}

/** Saves the present values under a name. A name that is there already is asked about first. */
export function SavePreset({
  values,
  profiles,
  onClose,
}: {
  values: StartValues;
  profiles: ToolProfile[];
  onClose(): void;
}) {
  // As the dialog shows them: a late answer of the tool changes nothing here.
  const [kept] = useState(values);
  const list = useRpcQuery("agents.presets", {}, { staleTime: 0 });
  const save = useRpcMutation("agents.preset_save");
  const text = useStartText(profiles);
  const [problem, setProblem] = useState<RpcError>();
  const [asked, setAsked] = useState<{ name: string; row: AgentPreset }>();
  const [busy, setBusy] = useState(false);
  const send = async (name: string, row?: AgentPreset) => {
    setBusy(true);
    setProblem(undefined);
    try {
      await save.mutateAsync({ ...(row && { id: row.id, version: row.version }), name, ...kept });
      void list.refetch();
      onClose();
    } catch (error) {
      const refused = error instanceof RpcError ? error : new RpcError("internal");
      const stale = refused.code === "agents.preset_name_taken" || refused.code === "agents.preset_changed";
      // Another window was faster: the next question is about what it saved.
      const now = stale ? sameName((await list.refetch()).data?.items, name) : undefined;
      if (now && !row) setAsked({ name, row: now });
      else setProblem(refused);
    } finally {
      setBusy(false);
    }
  };
  return (
    // Portaled dialog events bubble through React; keep them away from the task form.
    <span
      style={{ display: "contents" }}
      onSubmit={(event) => event.stopPropagation()}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <PresetName
        title="시작 프로필 저장"
        confirm="저장"
        busy={busy}
        problem={problem}
        onClose={onClose}
        onSubmit={(name) => {
          const row = sameName(list.data?.items, name);
          if (row) setAsked({ name, row });
          else void send(name);
        }}
      >
        <p>{text(kept)}</p>
      </PresetName>
      {asked && (
        <ConfirmDialog
          open
          title="같은 이름의 시작 프로필을 이 값으로 바꿀까요?"
          body={`저장된 값: ${text(asked.row)}`}
          confirmLabel="바꾸기"
          tone="primary"
          onCancel={() => setAsked(undefined)}
          onConfirm={() => {
            setAsked(undefined);
            void send(asked.name, asked.row);
          }}
        >
          <p>바꿀 값: {text(kept)}</p>
        </ConfirmDialog>
      )}
    </span>
  );
}
