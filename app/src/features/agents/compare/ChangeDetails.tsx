import { useState } from "react";
import type { ChangeOverlap, ComparedFile, SemanticQuery } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";
import { SemanticComparison } from "../semantic/SemanticComparison";
import s from "./Compare.module.css";
import { type Jump, Location } from "./Location";
import { type Report, type ResultRow, unavailable } from "./model";

const statusNames = { added: "추가", modified: "수정", deleted: "삭제", renamed: "이름 변경", unmerged: "충돌" };
const coordinates = (start: number, count: number) =>
  count > 1 ? start + "–" + (start + count - 1) + "줄" : count ? start + "줄" : start + "줄 앞";
function FileRow({ file: f }: { file: ComparedFile }) {
  return (
    <details>
      <summary>
        {statusNames[f.status]} · {f.oldPath && shown(f.oldPath) + " → "}
        {shown(f.path)} {f.additions != null && f.deletions != null ? " · +" + f.additions + " / −" + f.deletions : ""}
      </summary>
      <small>
        {[
          f.staged && "스테이지됨",
          f.unstaged && "작업 사본 변경",
          f.untracked && "추적 전",
          f.conflicted && "Git 충돌",
        ]
          .filter(Boolean)
          .join(" · ")}
      </small>
      {f.reason && <p>{unavailable[f.reason]}</p>}
      {!f.inWorkdir && !f.reason && <p>작업 폴더 밖의 변경입니다. 심볼 분석에서 제외합니다.</p>}
      {f.ranges.map((r) => (
        <p key={JSON.stringify([r.oldStart, r.newStart])}>
          기준 {coordinates(r.oldStart, r.oldCount)} → 작업 {coordinates(r.newStart, r.newCount)}
        </p>
      ))}
    </details>
  );
}
function Pair({ pair, rows }: { pair: ChangeOverlap; rows: ResultRow[] }) {
  const title = (id: string) => shown(rows.find((r) => r.task.id === id)?.task.title ?? id);
  const missing = rows.some(
    (row) =>
      [pair.left, pair.right].includes(row.task.id) && (row.edits.reason || row.edits.files.some((f) => f.reason)),
  );
  return (
    <div className={s.stack}>
      <strong>
        {title(pair.left)} · {title(pair.right)}
      </strong>
      {pair.sharedWorktree && (
        <p className={s.problem}>두 작업이 같은 작업 폴더를 사용합니다. 한쪽에서 바꾼 파일은 다른 쪽에도 반영됩니다.</p>
      )}
      {pair.sameRepository === true ? (
        <div className={s.stack}>
          {missing && <p className={s.warning}>읽은 변경만 비교했습니다. 확인하지 못한 파일이 있습니다.</p>}
          <div className={s.line}>
            <span>같은 파일 {pair.paths.length}개</span>
            <span>
              {pair.sameBase
                ? "같은 구간 " + pair.overlappingPaths.length + "개"
                : "같은 기준 커밋을 확인할 수 없어 구간 비교 생략"}
            </span>
            <span>Git 충돌 {pair.conflictedPaths.length}개</span>
          </div>
          {pair.paths.length > 0 && (
            <div className={s.stream}>
              {pair.paths.map((path) => (
                <p key={path}>
                  {shown(path)} {pair.overlappingPaths.includes(path) && " · 같은 구간"}
                  {pair.conflictedPaths.includes(path) && " · Git 충돌"}
                </p>
              ))}
            </div>
          )}
        </div>
      ) : (
        <p>
          {pair.sameRepository === false ? "서로 다른 저장소입니다." : "같은 저장소인지 확인할 수 없어 구간 비교 생략."}
        </p>
      )}
    </div>
  );
}
type Choice = SemanticQuery & { title: string };
function Selector({
  value,
  options,
  select,
  label,
  optional,
}: {
  value?: Choice;
  options: Choice[];
  select: (value?: Choice) => void;
  label: string;
  optional?: boolean;
}) {
  const key = (row?: Choice) => (row ? JSON.stringify([row.id, row.path]) : "");
  return (
    <label className={s.stack}>
      {label}
      <select value={key(value)} onChange={(e) => select(options.find((o) => key(o) === e.target.value))}>
        {optional && <option value="">비교할 다른 파일 없음</option>}
        {options.map((row) => (
          <option key={key(row)} value={key(row)}>
            {shown(row.title)} · {shown(row.path)}
          </option>
        ))}
      </select>
    </label>
  );
}
const supported = (path: string) =>
  path.split("/").every((part) => part && !part.startsWith(".")) &&
  /\.(?:rs|[cm]?[tj]s|[tj]sx|pyi?|go|sh|bash|ya?ml|toml|json)$/.test(path);
function Symbols({ rows }: { rows: ResultRow[] }) {
  const options: Choice[] = rows.flatMap(({ task, edits }) =>
    edits.archived || edits.reason || !edits.expect
      ? []
      : edits.files.flatMap((f) =>
          f.reason || f.conflicted || !f.inWorkdir || !supported(f.path)
            ? []
            : [{ id: task.id, title: task.title, path: f.path, expect: edits.expect! }],
        ),
  );
  const [picked, select] = useState<Choice>();
  const [target, compare] = useState<Choice | null>();
  const [jump, open] = useState<Jump>();
  const left = picked ?? options[0];
  if (!left) return null;
  const others = options.filter((row) => row.id !== left.id);
  const right = target === undefined ? others.find((row) => row.path === left.path) : (target ?? undefined);
  function onOpen(id: string, path: string, line: number, digest: string) {
    const match = [left, right].find((choice) => choice?.id === id);
    if (match) open({ ...match, path, line, digest });
  }
  return (
    <div className={s.group}>
      <h3 className={s.heading}>함수·타입 변경</h3>
      <Selector
        label="분석할 파일"
        options={options}
        value={left}
        select={(value) => {
          select(value);
          compare(undefined);
        }}
      />
      {others.length > 0 && (
        <Selector
          label="함께 비교할 파일"
          options={others}
          value={right}
          select={(value) => compare(value ?? null)}
          optional
        />
      )}
      <SemanticComparison left={left} right={right} onOpen={onOpen} />
      {jump && <Location jump={jump} close={() => open(undefined)} />}
    </div>
  );
}

export function ChangeDetails({ report: { rows, overlaps } }: { report: Report }) {
  return (
    <>
      {overlaps.length > 0 && (
        <section className={s.group}>
          <h3 className={s.heading}>변경 겹침</h3>
          <small>
            같은 구간은 기준 파일의 같은 줄이나 삽입 위치를 바꾼 경우입니다. Git 충돌은 겹치는 경로에 이미 표시된 충돌만
            셉니다. 병합 결과를 예측하거나 파일을 변경하지 않습니다.
          </small>
          {overlaps.map((p) => (
            <Pair pair={p} key={JSON.stringify([p.left, p.right])} rows={rows} />
          ))}
        </section>
      )}
      <section className={s.group}>
        <h3 className={s.heading}>파일별 변경 구간</h3>
        {rows.map(({ task, edits }) => (
          <details key={task.id}>
            <summary>
              {shown(task.title)} · {edits.reason ? unavailable[edits.reason] : edits.files.length + "개"}
            </summary>
            {edits.files.length > 0 && (
              <div className={s.ranges}>
                {edits.files.map((file) => (
                  <FileRow file={file} key={file.path} />
                ))}
              </div>
            )}
          </details>
        ))}
      </section>
      <Symbols rows={rows} />
    </>
  );
}
