import { useMemo, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button, TextArea } from "../../../ui";
import { shown } from "../chat/unseen";
import { instructionParts } from "../context/model";
import type { AgentTask } from "../model";
import { type Choices, MEMO_LIMIT, type Mode, RUN_LIMIT } from "./model";
import s from "./Records.module.css";
import { lastInstruction, type Menu } from "./read";

interface Props {
  task: AgentTask;
  mode: Mode;
  choices: Choices;
  menu: Menu;
  disabled: boolean;
  change(next: Partial<Choices>): void;
  reload(): void;
}

export function Fields({ task, mode, choices, menu, disabled, change, reload }: Props) {
  const recipe = mode === "recipe";
  const runs = recipe ? menu.runs.filter((run) => run.kind !== "service") : menu.runs;
  const selected = choices.run;
  const followUp = lastInstruction(task)?.text;
  const hasTerminalQuotes = useMemo(
    () => choices.instruction === "followUp" && followUp && instructionParts(followUp, "exclude").terminalQuotes,
    [choices.instruction, followUp],
  );
  return (
    <fieldset className={s.fields} disabled={disabled}>
      <legend>{recipe ? "다시 사용할 내용" : "기록에 넣을 내용"}</legend>
      {recipe && (
        <label>
          구성 이름
          <input value={choices.name} maxLength={256} onChange={(e) => change({ name: e.target.value })} />
        </label>
      )}
      <label>
        지시
        <select
          aria-label="지시"
          value={choices.instruction}
          onChange={(e) =>
            change({ instruction: e.target.value as Choices["instruction"], includeTerminalQuotes: false })
          }
        >
          <option value="none">{recipe ? "지시 선택" : "넣지 않음"}</option>
          {task.prompt.trim() && <option value="prompt">처음 지시</option>}
          {menu.user && <option value="user">대화의 최근 지시</option>}
          {followUp && <option value="followUp">마지막으로 전달한 추가 지시</option>}
        </select>
      </label>
      {hasTerminalQuotes && (
        <label>
          <input
            type="checkbox"
            checked={choices.includeTerminalQuotes}
            onChange={(e) => change({ includeTerminalQuotes: e.target.checked })}
          />{" "}
          터미널 인용으로 보이는 제목과 코드 포함
        </label>
      )}
      {recipe && !task.prompt.trim() && !menu.user && !followUp && (
        <p role="status">이 작업에 저장할 지시가 없습니다.</p>
      )}
      {recipe ? (
        <>
          <label>
            <input type="checkbox" checked={choices.profile} onChange={(e) => change({ profile: e.target.checked })} />{" "}
            같은 도구 사용
          </label>
          <label>
            <input
              type="checkbox"
              checked={choices.criteria}
              onChange={(e) => change({ criteria: e.target.checked })}
            />{" "}
            완료 조건 포함
          </label>
          {!!menu.workflows.length && <WorkflowField menu={menu} task={task} choices={choices} change={change} />}
          <p>
            완료 표시는 초기화하고 다른 작업의 결과를 받는 조건은 직접 확인으로 바꿉니다. 이전 권한과 승인은 저장하지
            않습니다.
          </p>
        </>
      ) : (
        <>
          <p>현재 상태를 기록합니다. 작업 이름은 노트의 출처로만 표시합니다.</p>
          {menu.answer ? (
            <label>
              <input type="checkbox" checked={choices.answer} onChange={(e) => change({ answer: e.target.checked })} />{" "}
              최근 답변 포함
            </label>
          ) : (
            <p>최근 대화 목차에서 선택할 답변이 없습니다.</p>
          )}
        </>
      )}
      <label>
        {recipe ? "검사 정의 추가" : "실행"}
        <select
          aria-label={recipe ? "검사 정의 추가" : "실행"}
          value={selected?.id ?? ""}
          onChange={(e) =>
            change({ run: runs.find((item) => item.id === e.target.value), evidence: false, failures: false })
          }
        >
          <option value="">넣지 않음</option>
          {runs.map((run) => (
            <option key={run.id} value={run.id}>
              {shown(run.defId)} · {new Date(run.startedMs).toLocaleString("ko")} · {shown(run.id)}
            </option>
          ))}
        </select>
      </label>
      <p>이 작업에서 실행한 최근 {RUN_LIMIT}건 중 선택할 수 있습니다.</p>
      {!recipe && selected && selected.kind !== "service" && (
        <>
          <label>
            <input
              type="checkbox"
              checked={choices.evidence}
              onChange={(e) => change({ evidence: e.target.checked })}
            />{" "}
            검증 근거 포함
          </label>
          <label>
            <input
              type="checkbox"
              checked={choices.failures}
              onChange={(e) => change({ failures: e.target.checked })}
            />{" "}
            미해결 실패 포함
          </label>
        </>
      )}
      <label>
        참고 자료 묶음
        <select
          aria-label="참고 자료 묶음"
          value={choices.bundle?.id ?? ""}
          onChange={(e) => change({ bundle: menu.bundles.find((item) => item.id === e.target.value) })}
        >
          <option value="">넣지 않음</option>
          {menu.bundles.map((item) => (
            <option key={item.id} value={item.id}>
              {shown(item.name)} · 자료 {item.count}개
            </option>
          ))}
        </select>
      </label>
      {choices.bundle && (
        <p>선택한 묶음의 인용 {choices.bundle.count}개만 넣습니다. 묶음에 저장된 작업 구성은 가져오지 않습니다.</p>
      )}
      {!recipe && (
        <label>
          사용자 메모
          <TextArea
            value={choices.memo}
            maxRows={6}
            maxLength={MEMO_LIMIT}
            onChange={(e) => change({ memo: e.target.value })}
          />
        </label>
      )}
      {menu.missing && <p role="status">일부 목록을 불러오지 못했습니다.</p>}
      <div>
        <Button size="sm" onClick={reload}>
          목록 다시 읽기
        </Button>
      </div>
    </fieldset>
  );
}

function WorkflowField({ menu, task, choices, change }: Pick<Props, "menu" | "task" | "choices" | "change">) {
  const [before, page] = useState<string | null>(null);
  const list = useRpcQuery("workflows.list", { task: task.id, before }, { enabled: !!before, staleTime: 0 });
  const items = before ? (list.data?.runs ?? []) : menu.workflows;
  const next = before ? list.data?.next : menu.nextWorkflow;
  const selected = choices.workflow;
  const options = selected && !items.some((v) => v.id === selected.id) ? [selected, ...items] : items;
  return (
    <>
      <label>
        워크플로 구성
        <select
          aria-label="워크플로 구성"
          disabled={!!before && (list.isFetching || list.isError)}
          value={selected?.id ?? ""}
          onChange={(event) => change({ workflow: options.find((v) => v.id === event.target.value) })}
        >
          <option value="">넣지 않음</option>
          {options.map((item) => (
            <option key={item.id} value={item.id}>
              {shown(item.definition.name)} · 버전 {item.definition.version} ·{" "}
              {new Date(item.updatedMs).toLocaleString("ko")}
            </option>
          ))}
        </select>
      </label>
      {before && list.isError && (
        <p role="alert">이전 워크플로를 읽을 수 없습니다. 최근 실행으로 돌아가 다시 확인하세요.</p>
      )}
      {before && (
        <Button size="sm" onClick={() => page(null)}>
          최근 워크플로 보기
        </Button>
      )}
      {next && next !== before && (
        <Button size="sm" onClick={() => page(next)}>
          이전 워크플로 보기
        </Button>
      )}
      {selected && (
        <p>이 작업과 연결된 정의의 해당 버전만 참조합니다. 실행 이력과 자동 실행 허용은 복사하지 않습니다.</p>
      )}
    </>
  );
}
