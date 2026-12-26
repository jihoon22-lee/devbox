import { useEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, Dialog, TextArea, useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import s from "../Agents.module.css";
import { INPUT_BYTES } from "../limits";
import type { AgentTask } from "../model";
import { useAgentsUi } from "../ui";
import { BLOCKED_RECEIVER, maskFailure, program } from "./ConfirmReceiver";
import { collect, type HandoverFacts } from "./collect";
import { ANSWER_BYTES, bytes, handoverText, limited, visibleText } from "./compose";
import { maskHandover } from "./maskHandover";

export const HANDOVER_TITLE = "다른 도구로 인계";

export function HandoverDialog({ task, onClose }: { task: AgentTask; onClose: () => void }) {
  const client = useRpc();
  const past = useRpcQuery("agents.past", { id: task.id });
  const folder = past.isError ? undefined : past.data?.leaves.folder;
  const profiles = useRpcQuery("agents.profiles", {});
  const [facts, setFacts] = useState<HandoverFacts>();
  const [reading, setReading] = useState(true);
  const [goal, setGoal] = useState<string>();
  const [chosen, setChosen] = useState<number[]>([]);
  const [left, setLeft] = useState<string>();
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState("");
  const ime = useRef(false);
  const current = useRef(0);
  const busy = useRef(false);
  // An open dialog describes one snapshot, even if its conversation keeps answering.
  const [source, setSource] = useState(task);
  useEffect(() => {
    const mine = ++current.current;
    void collect(client, source).then((next) => {
      if (current.current !== mine) return;
      setFacts(next);
      setReading(false);
    });
    return () => {
      current.current++;
    };
  }, [client, source]);
  const retry = () => {
    if (reading || waiting || ime.current || composing()) return;
    setReading(true);
    setSource({ ...task });
    if (profiles.isError) void profiles.refetch();
  };
  const close = () => {
    if (ime.current || composing()) return;
    current.current++;
    onClose();
  };
  const tools = profiles.data?.items;
  const [picked, pick] = useState<string>();
  const blocked = profiles.data?.handoverBlocked ?? [];
  const profile = tools?.find((tool) => tool.id === picked && !blocked.includes(tool.id));
  const disabled = !facts || past.isPending || past.isFetching || reading || waiting || !profile || profiles.isError;
  const goalText = goal ?? facts?.goal ?? "";
  const leftText = left ?? facts?.left ?? "";
  const text = facts ? handoverText({ ...facts, goal: goalText }, chosen, leftText).trimEnd() : "";
  const next = async () => {
    if (disabled || busy.current || ime.current || composing()) return;
    const mine = current.current;
    busy.current = true;
    setWaiting(true);
    setError("");
    try {
      if (!facts) return;
      const answer = await maskHandover(
        client,
        { ...facts, goal: goalText },
        chosen,
        leftText,
        () => mine === current.current,
      );
      if (mine !== current.current || ime.current || composing()) return;
      const prompt = visibleText(answer.text).trimEnd();
      if (bytes(prompt) > INPUT_BYTES) {
        setError("지시문은 64 KiB까지 보낼 수 있습니다.");
        return;
      }
      useToasts.getState().push({ tone: "info", title: "비밀 " + answer.count + "곳을 가렸습니다." });
      useAgentsUi.getState().setCreating(
        true,
        {
          handover: { from: source.id },
          profile: profile.id,
          kind: folder === null ? "managed" : "directory",
          path: folder ?? "",
          prompt,
        },
        null,
      );
      onClose();
    } catch (error) {
      if (mine === current.current) setError(maskFailure(error));
    } finally {
      busy.current = false;
      setWaiting(false);
    }
  };
  return (
    <Dialog
      open
      title={HANDOVER_TITLE}
      width={560}
      onOpenChange={close}
      footer={
        <>
          <Button onClick={close}>취소</Button>
          <Button variant="primary" aria-disabled={disabled || undefined} onClick={() => void next()}>
            다음
          </Button>
        </>
      }
    >
      <div
        className={s.form}
        onCompositionStart={() => {
          ime.current = true;
        }}
        onCompositionEnd={() => {
          ime.current = false;
        }}
      >
        <p>대화 전체, 명령의 출력과 로그, 환경 변수, 그림, 권한과 위임은 넣지 않습니다.</p>
        {(reading || profiles.isLoading) && <p role="status">대화를 읽는 중…</p>}
        {past.isFetching && <p role="status">폴더를 확인하는 중…</p>}
        {past.isError && (
          <p role="alert">
            폴더를 확인하지 못했습니다. 다음 단계에서 위치를 선택하세요.{" "}
            <Button
              aria-disabled={past.isFetching || waiting || undefined}
              onClick={() => {
                if (!waiting && !past.isFetching && !ime.current && !composing()) void past.refetch();
              }}
            >
              다시 시도
            </Button>
          </p>
        )}
        {facts && (
          <>
            <label className={s.field}>
              목표
              <TextArea
                className={s.control}
                value={goal ?? visibleText(goalText)}
                readOnly={waiting}
                onChange={(event) => setGoal(event.target.value)}
                maxRows={5}
              />
            </label>
            <fieldset className={s.places}>
              <legend>결정</legend>
              <p className={s.muted}>넣을 답을 고르세요. 하나에 4 KiB, 모두 24 KiB까지 넣습니다.</p>
              {facts.answers.map(({ position, text }) => (
                <label className={s.check} key={position}>
                  <input
                    type="checkbox"
                    aria-disabled={waiting || undefined}
                    checked={chosen.includes(position)}
                    onChange={(event) => {
                      if (waiting || ime.current || composing()) return;
                      setChosen(event.target.checked ? [...chosen, position] : chosen.filter((at) => at !== position));
                    }}
                  />
                  <span className={s.said}>{visibleText(limited(text, ANSWER_BYTES))}</span>
                </label>
              ))}
            </fieldset>
            <label className={s.field}>
              남은 문제
              <TextArea
                className={s.control}
                value={left ?? visibleText(leftText)}
                readOnly={waiting}
                onChange={(event) => setLeft(event.target.value)}
                maxRows={5}
              />
            </label>
            <p className={s.muted}>다음 단계에서 비밀을 가린 글을 확인하고 고칠 수 있습니다.</p>
            <p className={s.said}>{visibleText(text)}</p>
          </>
        )}
        {waiting && <p role="status">비밀이 있는지 확인하는 중…</p>}
        {!!tools?.length && (
          <fieldset className={s.places} disabled={waiting}>
            <legend>받는 도구</legend>
            <p>다음을 누르면 고른 도구를 실행해 지원하는 기능을 확인합니다.</p>
            {tools.map((tool) => (
              <label key={tool.id} className={s.check}>
                <input
                  type="radio"
                  name="receiver"
                  disabled={blocked.includes(tool.id)}
                  checked={profile === tool}
                  onChange={() => pick(tool.id)}
                />
                {visibleText(tool.label)} ({visibleText(tool.id)}) · {program(tool, "chat")}
                {blocked.includes(tool.id) && ` · ${BLOCKED_RECEIVER}`}
              </label>
            ))}
          </fieldset>
        )}
        {profiles.data && !tools?.length && <p role="alert">사용할 도구가 없습니다.</p>}
        {(profiles.isError || facts?.timelineFailed || facts?.files === null || facts?.checks === null) && (
          <p role="alert">
            {profiles.isError
              ? "도구를 읽지 못했습니다."
              : facts?.timelineFailed
                ? "대화를 모두 읽지 못했습니다."
                : "변경 파일이나 검증 결과를 읽지 못했습니다."}
            <Button aria-disabled={reading || waiting || undefined} onClick={retry}>
              다시 시도
            </Button>
          </p>
        )}
        {error && (
          <p role="alert">
            {error}{" "}
            <Button aria-disabled={disabled || undefined} onClick={() => void next()}>
              다시 시도
            </Button>
          </p>
        )}
      </div>
    </Dialog>
  );
}
