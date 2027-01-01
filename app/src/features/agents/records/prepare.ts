import type { RpcClient } from "../../../rpc/client";
import type { ContextBundle, InsertSource } from "../../../rpc/gen/rpc";
import { resultLabel } from "../../runs/runPresentation";
import { shown } from "../chat/unseen";
import { instructionParts, nameOf } from "../context/model";
import { criteriaProblem, sources } from "../criteria/model";
import { bytes, visibleText } from "../handover/compose";
import { INPUT_BYTES, MASK_BYTES } from "../limits";
import { type AgentTask, stateLabel } from "../model";
import { type Choices, MEMO_LIMIT, type Mode, project, proofLines, RecordProblem, recipeCriteria } from "./model";
import { lastInstruction, selectedRun, selectedSources, selectedText } from "./read";

export interface Preview {
  text: string;
  warnings: string[];
  masked: boolean;
  links: InsertSource[];
  stamp: string;
  bundle?: ContextBundle;
}

const sourceStates = {
  current: "원본 확인",
  changed: "원본 변경됨 · 저장된 인용",
  unknown: "현재 원본 확인 불가 · 저장된 인용",
  gone: "원본 없음 · 저장된 인용",
};

function bounded(text: string) {
  if (bytes(text) > INPUT_BYTES) throw new RecordProblem("64 KiB보다 큽니다. 선택한 자료나 메모를 줄여 주세요.");
  return text;
}

/** Rebuild immediately before handing off. Compare only the reviewed payload and its provenance.
 * Keep all unmasked input inside this call and never cut off part of a value before masking. */
export async function prepare(
  client: RpcClient,
  original: AgentTask,
  chosen: Choices,
  mode: Mode,
  id: string,
  signal: AbortSignal,
): Promise<Preview> {
  const task = await client.call("agents.get", { id: original.id }, { signal });
  if (
    task.id !== original.id ||
    task.createdMs !== original.createdMs ||
    project(task) !== project(original) ||
    task.projectId !== original.projectId ||
    task.mode !== original.mode
  ) {
    throw new RecordProblem("작업 또는 프로젝트가 바뀌었습니다. 작업을 다시 여세요.");
  }
  if (chosen.memo.length > MEMO_LIMIT) throw new RecordProblem(`메모를 ${MEMO_LIMIT}자 이내로 줄여 주세요.`);
  const warnings: string[] = [];
  let masked = false;
  async function mask(text: string) {
    if (!text) return "";
    if (bytes(text) > MASK_BYTES)
      throw new RecordProblem("256 KiB보다 큰 글은 비밀 값을 확인할 수 없습니다. 선택에서 빼 주세요.");
    const safe = await client.call("secrets.mask", { text }, { signal });
    masked ||= safe.count > 0;
    return visibleText(safe.text);
  }
  const refs = await selectedSources(client, task, chosen, signal);
  const selected = await selectedRun(client, task, chosen, signal);
  const text = await selectedText(client, task, chosen, signal);
  const followUp = chosen.instruction === "followUp";
  if (followUp && chosen.includeTerminalQuotes) {
    const previous = lastInstruction(original);
    const current = lastInstruction(task);
    if (
      !previous ||
      !current ||
      current.atMs !== previous.atMs ||
      current.instructionId !== previous.instructionId ||
      current.text !== previous.text
    ) {
      throw new RecordProblem("마지막으로 전달한 추가 지시가 바뀌었습니다. 창을 닫고 다시 선택하세요.");
    }
  }
  const terminal = chosen.includeTerminalQuotes ? "include" : "exclude";
  const {
    instruction: prompt,
    attachments,
    terminalQuotes,
  } = instructionParts(text.prompt, followUp ? terminal : undefined);
  if (attachments) warnings.push("이전 지시에 붙인 참고 자료를 분리했습니다. 필요한 자료는 묶음에서 다시 고르세요.");
  if (terminalQuotes) {
    if (chosen.includeTerminalQuotes) {
      warnings.push("터미널 인용으로 보이는 제목과 코드를 포함했습니다. 이전 자료가 남아 있는지 확인하세요.");
    } else {
      if (mode === "recipe" && !prompt.trim())
        throw new RecordProblem("터미널 인용을 빼면 지시가 남지 않습니다. 직접 쓴 코드라면 포함을 선택하세요.");
      warnings.push("터미널 인용으로 보이는 제목과 코드를 뺐습니다. 직접 쓴 코드라면 다시 선택해서 포함하세요.");
    }
  }
  const references = refs.map(({ source, status, redacted }) => {
    masked ||= redacted || !!source.masked;
    const scope = source.projectId ? `프로젝트 ${shown(source.projectId)}` : "프로젝트 미연결";
    return `${nameOf(source)} · ${scope} · ${sourceStates[status]}\n${source.excerpt}`;
  });
  if (refs.some(({ source }) => source.projectId && source.projectId !== task.projectId)) {
    warnings.push("다른 프로젝트에서 가져온 자료가 있습니다. 출처와 내용을 확인하세요.");
  }
  if (refs.some((entry) => entry.status !== "current")) {
    warnings.push("현재 원본과 대조할 수 없거나 달라진 자료가 있습니다. 미리 본 저장된 인용을 사용합니다.");
  }
  const revision = [
    task.id,
    task.state,
    task.chat?.generation,
    task.closedMs,
    text.rows,
    text.result?.turn,
    text.result?.change,
    selected?.run.id,
    selected?.run.attemptId,
    selected?.proof?.current,
    refs.map(({ source, status }) => [source.revision, status]),
  ];
  if (mode === "record") {
    // A generated title may end inside a secret. Only the note's source-label
    // masking knows that this value has been shortened.
    const links: InsertSource[] = [{ kind: "task", id: task.id, label: task.title }];
    const blocks = ["## 개발 기록", `작업 상태 · ${stateLabel(task.state, task.firstInstruction)}`];
    if (prompt) blocks.push(`### 지시\n${prompt}`);
    if (text.result) {
      // A closed row can be a partial response from an interrupted turn. No
      // generation-bound success receipt is available in this read interface.
      warnings.push(
        text.result.turn
          ? "최근 답변은 실패하거나 중단된 회차의 일부일 수 있습니다. 기록에 남길 내용을 확인하세요."
          : "회차를 알 수 없는 답변입니다. 하위 작업에서 보낸 답변일 수 있습니다.",
      );
      blocks.push(`### 최근 답변 · 완료 여부 미확인 · ${text.rows.answer}번\n${text.result.text}`);
    }
    if (selected) {
      const { run, proof, runs } = selected;
      links.push({ kind: "run", id: run.id, label: "선택한 실행" });
      blocks.push(
        `### 실행 · ${run.defId}\n${run.id} · ${resultLabel(run)} · ${new Date(run.startedMs).toLocaleString("ko")}`,
      );
      if (proof) {
        blocks.push(...proofLines(proof, runs, chosen.evidence, chosen.failures));
        if (proof.validity !== "current")
          warnings.push("현재 코드에서 확인한 결과가 아닙니다. 검사 시점을 확인하세요.");
      }
    }
    if (references.length) blocks.push("### 참고 자료", ...references);
    if (chosen.memo.trim()) blocks.push(`### 사용자 메모\n${chosen.memo}`);
    const markdown = bounded(await mask(blocks.join("\n\n")));
    return { links, text: markdown, warnings, masked, stamp: JSON.stringify(revision) };
  }

  const name = (await mask(chosen.name)).trim();
  if (!name || bytes(name) > 256) throw new RecordProblem("구성 이름을 256바이트 이내로 적어 주세요.");
  const instruction = bounded(await mask(prompt));
  if (!instruction.trim()) throw new RecordProblem("구성에 저장할 지시를 고르세요.");
  const profile = chosen.profile ? task.profile : null;
  const stored = chosen.criteria ? await client.call("agents.criteria", { id: task.id }, { signal }) : null;
  if (stored && stored.id !== task.id) throw new RecordProblem("이 작업의 완료 조건을 다시 확인하세요.");
  const criteria = recipeCriteria(stored?.items ?? [], selected?.run);
  if (criteria.length) {
    // Labels are single lines. Mask them together and reject any changed boundary.
    const labels = (await mask(criteria.map((row) => row.label).join("\n"))).split("\n");
    if (labels.length !== criteria.length) throw new RecordProblem("완료 조건을 안전하게 구분할 수 없습니다.");
    for (const [index, label] of labels.entries()) criteria[index]!.label = label;
  }
  const problem = criteriaProblem(criteria);
  if (problem) throw new RecordProblem(problem);
  let workflowId: string | null = null;
  const selectedFlow = chosen.workflow;
  if (selectedFlow) {
    const origin = await client.call("workflows.run", { id: selectedFlow.id }, { signal });
    const source = origin.definition;
    const related =
      origin.steps.some((row) => row.task === task.id) ||
      source.steps.some(
        ({ action }) =>
          (action.type === "followUp" && action.task === task.id) ||
          (action.type === "wait" && action.target.type === "task" && action.target.id === task.id),
      );
    if (
      !related ||
      origin.id !== selectedFlow.id ||
      source.id !== selectedFlow.definition.id ||
      source.version !== selectedFlow.definition.version ||
      source.name !== selectedFlow.definition.name
    ) {
      throw new RecordProblem("작업과 연결된 워크플로를 다시 확인하세요.");
    }
    workflowId = `${source.id}#${source.version}`;
  }
  const bundle: ContextBundle = {
    id,
    projectId: task.projectId,
    version: 0,
    name,
    sources: refs.map(({ source }) => source),
    recipe: { instruction, profile, criteria, workflowId },
  };
  const lines = [`구성 · ${name}`, `지시\n${instruction}`, `도구 · ${profile ?? "새 작업에서 선택"}`];
  if (selectedFlow)
    lines.push(`워크플로 · ${selectedFlow.definition.name} · 버전 ${selectedFlow.definition.version} · ${workflowId}`);
  for (const { label, source } of criteria) {
    lines.push(`- ${label} · ${sources[source.kind]}${source.kind === "check" ? ` · ${source.definition}` : ""}`);
  }
  if (references.length) lines.push("참고 자료", ...references);
  const preview = bounded(lines.join("\n\n"));
  // An identifier cannot be edited by a redaction without changing its meaning.
  if ((await mask(preview)) !== preview)
    throw new RecordProblem("가릴 값이나 보이지 않는 문자가 있습니다. 도구·검사·자료를 다시 선택하세요.");
  return { bundle, links: [], text: preview, warnings, masked, stamp: JSON.stringify([...revision, stored?.version]) };
}
