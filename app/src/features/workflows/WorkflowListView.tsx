import type { WorkflowList } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { type Template, templates } from "./graph";
import { show, stateLabels, time } from "./model";
import s from "./Workflow.module.css";

export function WorkflowListView({
  data,
  ready,
  before,
  page,
  create,
  edit,
  inspect,
  manage,
}: {
  data?: WorkflowList;
  ready: boolean;
  before: string | null;
  page(target: string | null): void;
  create(template?: Template): void;
  edit(id: string): void;
  inspect(id: string, change: number): void;
  manage(): void;
}) {
  return (
    <>
      <div className={s.spread}>
        <p>단계를 연결해 작업을 준비하고, 실행별로 결과와 다음에 할 일을 확인하세요.</p>
        <div className={s.line}>
          <Button onClick={manage}>자동 실행 관리</Button>
          <Button variant="primary" onClick={() => create()}>
            새 워크플로
          </Button>
        </div>
      </div>
      <details open={data ? !data.definitions.length : undefined}>
        <summary>예제로 시작하기</summary>
        <div className={s.grid}>
          {templates.map(({ id, name, hint }) => (
            <div className={s.card} key={id}>
              <h3>{name}</h3>
              <small>{hint}</small>
              <Button size="sm" aria-label={name + " 예제 사용"} onClick={() => create(id)}>
                예제 사용
              </Button>
            </div>
          ))}
        </div>
      </details>
      {data && (
        <div className={s.grid}>
          <section className={s.group}>
            <h2>저장한 워크플로</h2>
            {!data.definitions.length && <p>저장한 워크플로가 없습니다.</p>}
            {data.definitions.map(({ id, name, version }) => (
              <div key={id} className={s.card}>
                <div className={s.spread}>
                  <strong>
                    {show(name)} · 버전 {version}
                  </strong>
                  <Button size="sm" disabled={!ready} aria-label={show(name) + " 편집"} onClick={() => edit(id)}>
                    편집
                  </Button>
                </div>
                <small>{show(id)}</small>
              </div>
            ))}
          </section>
          <section className={s.group}>
            <div className={s.spread}>
              <h2>{before ? "이전 실행" : "최근 실행"}</h2>
              {before && (
                <Button size="sm" onClick={() => page(null)}>
                  최근 실행 보기
                </Button>
              )}
            </div>
            {!data.runs.length && <p>실행 기록이 없습니다.</p>}
            {data.runs.map(({ id, definition, state, awaiting, change, updatedMs }) => (
              <div key={id} className={s.card} data-pending={awaiting > 0}>
                <strong>
                  {show(definition.name)} · 버전 {definition.version}
                </strong>
                <div className={s.spread}>
                  <span>
                    {stateLabels[state]}
                    {awaiting > 0 && " · 확인 대기 " + awaiting}
                  </span>
                  <Button
                    size="sm"
                    disabled={!ready}
                    aria-label={show(definition.name) + " 진행 보기"}
                    onClick={() => inspect(id, change)}
                  >
                    진행 보기
                  </Button>
                </div>
                <small>
                  {time(updatedMs)} 변경 · {show(id)}
                </small>
              </div>
            ))}
            {data.next && (
              <Button disabled={!ready} onClick={() => page(data.next)}>
                이전 실행 더 보기
              </Button>
            )}
          </section>
        </div>
      )}
    </>
  );
}
