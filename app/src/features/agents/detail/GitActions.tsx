import { ChevronDown } from "lucide-react";
import type { useRpcMutation } from "../../../rpc/query";
import { Banner, Button, Menu } from "../../../ui";
import type { AgentTask } from "../model";
import type { useAgentResult } from "./data";
import type { EditIntent } from "./ReviewDialogs";
import type { useReviewAction } from "./useReviewAction";

/** [기준 반영], [병합] and [PR 만들기] of a task with a work folder. */
export function GitButtons({
  blocked,
  askReflect,
  destructive,
  setEdit,
  createPr,
}: {
  blocked: boolean;
  askReflect: () => void;
  destructive: ReturnType<typeof useReviewAction>;
  setEdit: (edit: EditIntent) => void;
  createPr: () => Promise<void>;
}) {
  return (
    <>
      <Button disabled={blocked} onClick={askReflect}>
        기준 반영
      </Button>
      <Menu
        trigger={
          <Button disabled={blocked}>
            병합 <ChevronDown size={14} aria-hidden="true" />
          </Button>
        }
        items={[
          {
            label: "병합 커밋으로 기록 유지",
            afterClose: true,
            onSelect: () => void destructive.open({ kind: "merge", strategy: "merge", message: null }),
          },
          { label: "커밋 하나로 합쳐 병합", afterClose: true, onSelect: () => setEdit({ kind: "squash" }) },
          {
            label: "기준 위로 옮긴 뒤 병합",
            afterClose: true,
            onSelect: () => void destructive.open({ kind: "merge", strategy: "rebase", message: null }),
          },
        ]}
      />
      <Button disabled={blocked} onClick={() => void createPr()}>
        PR 만들기
      </Button>
    </>
  );
}

export function ConflictBanner({
  task,
  conflict,
  rebaseConflict,
  blocked,
  sessionAlive,
  run,
  apply,
  send,
  abort,
  setConflict,
  setMergeOpen,
  askReflect,
}: {
  task: AgentTask;
  conflict: string[];
  rebaseConflict: boolean | undefined;
  blocked: boolean;
  sessionAlive: boolean;
  run: (operation: () => Promise<void>) => Promise<void>;
  apply: ReturnType<typeof useAgentResult>;
  send: ReturnType<typeof useRpcMutation<"agents.send">>;
  abort: ReturnType<typeof useRpcMutation<"agents.rebase_abort">>;
  setConflict: (files: string[] | undefined) => void;
  setMergeOpen: (open: boolean) => void;
  askReflect: () => void;
}) {
  return (
    <Banner
      tone="warn"
      actions={
        rebaseConflict ? (
          <>
            <Button disabled={blocked} onClick={() => setMergeOpen(true)}>
              충돌 해결
            </Button>
            <Button
              // Text sent while the agent waits could answer its approval prompt, as in the composer.
              disabled={blocked || !sessionAlive || task.toolExited || task.state === "waiting"}
              onClick={() =>
                void run(async () => {
                  apply(
                    await send.mutateAsync({
                      id: task.id,
                      text: `기준 브랜치 위로 rebase하다 충돌이 났습니다. 충돌 파일: ${conflict.join(", ")}. 충돌을 해결하고 git rebase --continue까지 마쳐 주세요.`,
                    }),
                  );
                  setConflict(undefined);
                })
              }
            >
              해결 지시 보내기
            </Button>
            <Button
              disabled={blocked}
              onClick={() =>
                void run(async () => {
                  apply(await abort.mutateAsync({ id: task.id }));
                  setConflict(undefined);
                })
              }
            >
              되돌리기
            </Button>
          </>
        ) : (
          <Button disabled={blocked} onClick={askReflect}>
            기준 반영 실행
          </Button>
        )
      }
    >
      충돌 파일 {conflict.length}개 · {conflict.join(", ")} ·{" "}
      {rebaseConflict && (!sessionAlive || task.toolExited)
        ? "에이전트를 정지했습니다. 작업 폴더에서 충돌을 해결하고 git rebase --continue를 마친 뒤 재개하거나, 되돌리기를 선택하세요."
        : "변경 내용을 확인해 충돌을 해결하세요."}
    </Banner>
  );
}
