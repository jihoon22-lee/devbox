import type { DatabaseView, DefinitionProblem } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { definitionReason } from "./texts";

export function editableDefinition(answer?: DatabaseView) {
  return answer && !answer.problem && answer.definition?.id === answer.id ? answer.definition : null;
}

export function ProblemPage({
  problem,
  id,
  path,
  text,
  onOpen,
  onSource,
}: {
  problem: DefinitionProblem;
  id: string | null;
  path: string;
  text(): string;
  onOpen(path: string): void;
  onSource(line: number): void;
}) {
  const line = problem.line ?? 1;
  const start = Math.max(0, line - 4);
  const same = problem.kind === "same_id";
  return (
    <div role="alert">
      <strong>데이터베이스를 그리지 못했습니다.</strong>
      <div>{definitionReason(problem, id)}</div>
      {same ? (
        <>
          {problem.paths.length >= 20 && <div>앞의 20개 경로까지만 보입니다.</div>}
          {problem.paths
            .filter((other) => other !== path)
            .map((other) => (
              <div key={other}>
                <button type="button" className={s.path} onClick={() => onOpen(other)}>
                  {visible(other)}
                </button>
              </div>
            ))}
        </>
      ) : (
        <>
          <div className={s.lines}>
            {text()
              .split(/\r?\n/)
              .slice(start, line + 3)
              .map((content, i) => {
                const number = start + i + 1;
                return (
                  <div key={number} data-problem={number === line || undefined}>
                    {number} {visible(content)}
                  </div>
                );
              })}
          </div>
          <Button size="sm" onClick={() => onSource(line)}>
            원문에서 고치기
          </Button>
        </>
      )}
    </div>
  );
}
