import { useLayoutEffect, useRef, useState } from "react";
import type {
  SemanticChange,
  SemanticLocation,
  SemanticQuery,
  SemanticReason,
  SemanticReport,
} from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { numbered, shown } from "../chat/unseen";
import s from "./SemanticComparison.module.css";

type Open = (id: string, path: string, line: number, digest: string) => void;
type Props = { left: SemanticQuery; right?: SemanticQuery; onOpen: Open };
type Answer = { id: string; path: string; reason: SemanticReason } | SemanticReport;

const reasons: Record<SemanticReason, string> = {
  missingServer: "언어 서버가 설치되어 있지 않습니다.",
  unsupported: "이 파일 형식 또는 심볼 비교를 지원하지 않습니다.",
  untrusted: "프로젝트의 실행 신뢰를 확인할 수 없습니다.",
  unavailable: "작업 파일 또는 언어 서버를 사용할 수 없습니다.",
  changed: "작업이나 비교 대상이 바뀌었습니다. 비교를 새로 열어 주세요.",
  outsideProject: "작업 폴더에서 허용된 파일인지 확인할 수 없습니다.",
  limited: "파일 또는 분석 결과가 크기 제한을 넘었습니다.",
  timedOut: "심볼 확인 시간이 초과되었습니다.",
  invalidResponse: "언어 서버가 보낸 심볼 정보를 확인할 수 없습니다.",
  busy: "다른 심볼 비교가 진행 중입니다. 잠시 뒤 다시 시도해 주세요.",
};
const labels = { added: "추가", removed: "삭제", changed: "수정", moved: "이동", renamed: "이름 변경" };

function safe(path: string) {
  return !path.includes("\\") && !path.includes(":") && path.split("/").every((p) => p && !p.startsWith("."));
}

function validDigest(value: string | null): value is string {
  return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
}

function anchor(item: SemanticChange) {
  return JSON.stringify([
    item.kind,
    item.beforeContainer ?? item.container,
    item.beforeName ?? item.name,
    item.oldLine,
  ]);
}

function title(item: SemanticChange, previous = false) {
  const scope = previous ? item.beforeContainer : item.container;
  const name = previous ? item.beforeName : item.name;
  return shown((scope ? scope + "::" : "") + name);
}

function Overlap({ left, right }: { left: SemanticReport; right: SemanticReport }) {
  if (
    !left.projectId ||
    !left.base ||
    !left.basePath ||
    left.projectId !== right.projectId ||
    left.base !== right.base ||
    left.basePath !== right.basePath
  ) {
    return <p>비교 기준이 달라 양쪽에서 바뀐 심볼을 확정할 수 없습니다.</p>;
  }
  const other = new Set(right.symbols.map(anchor));
  const shared = left.symbols.filter(
    (row) => (row.oldLine != null || left.path === right.path) && other.has(anchor(row)),
  );
  return (
    <div>
      <strong>확인한 변경 중 같은 심볼 {shared.length}개</strong>
      {shared.length > 0 && <> · {shared.map((row) => title(row, row.oldLine != null)).join(", ")}</>}
      <div className={s.note}>두 목록에 같은 심볼이 있어도 작업별 기여나 실제 충돌 여부는 따로 확인해야 합니다.</div>
    </div>
  );
}

function candidate(path: string) {
  return /(^|\/)(__tests__|tests?|specs?)\/|(^|\/)test_[^/]+$|[._](test|spec)\.[^/]+$/i.test(path);
}

function Jump({
  location: { path, line, digest },
  label,
  id,
  onOpen,
}: {
  location: SemanticLocation;
  label: string;
  id: string;
  onOpen: Open;
}) {
  if (!validDigest(digest) || !safe(path) || !Number.isSafeInteger(line) || line < 1) return null;
  return (
    <Button className={s.jump} size="sm" onClick={() => onOpen(id, path, line, digest)}>
      {label} · {numbered(path)} · {line}줄
    </Button>
  );
}

function Changes({ report, onOpen }: { report: SemanticReport; onOpen: Open }) {
  const { id, workPath, workDigest, symbols } = report;
  const unverified = symbols.some(
    (row) =>
      (row.line != null && !validDigest(workDigest)) ||
      [...row.references, ...row.definitions].some((ref) => !validDigest(ref.digest)),
  );
  return (
    <>
      {report.basePath && report.basePath !== report.path && (
        <span className={s.note}>기준 파일 · {numbered(report.basePath)}</span>
      )}
      {!report.definition && <span className={s.note}>정의 탐색 미지원</span>}
      {!report.references && <span className={s.note}>참조 탐색 미지원</span>}
      {(report.limited || unverified) && <span>일부 심볼이나 위치만 확인했습니다. 파일 변경도 확인하세요.</span>}
      {symbols.length === 0 && <span>확인한 심볼에 변경이 없습니다. 파일 변경도 확인하세요.</span>}
      {symbols.some((row) => row.references.some((ref) => validDigest(ref.digest) && candidate(ref.path))) && (
        <span className={s.note}>검사 후보는 확인한 참조 중 검사 파일로 보이는 경로입니다.</span>
      )}
      <ul className={s.list}>
        {symbols.map((row) => (
          <li className={s.line} key={anchor(row)}>
            <strong>
              {labels[row.change]} · {row.beforeName && title(row, true) !== title(row) && <>{title(row, true)} → </>}
              {title(row)}
            </strong>
            {row.oldLine != null && <span className={s.note}>기준 {row.oldLine}줄</span>}
            {row.line != null && workPath && validDigest(workDigest) && (
              <Jump
                location={{ path: workPath, line: row.line, digest: workDigest }}
                id={id}
                label="작업 파일"
                onOpen={onOpen}
              />
            )}
            {row.definitions.map((location) => (
              <Jump key={JSON.stringify(location)} location={location} id={id} label="정의" onOpen={onOpen} />
            ))}
            {row.references.map((location) => (
              <Jump
                key={JSON.stringify(location)}
                location={location}
                id={id}
                label={candidate(location.path) ? "검사 후보" : "참조"}
                onOpen={onOpen}
              />
            ))}
          </li>
        ))}
      </ul>
    </>
  );
}

function View({ left, right, onOpen }: Props) {
  const { client, state } = useRpcSession();
  const active = useRef<AbortController | null>(null);
  const [answers, setAnswers] = useState<Answer[]>([]);
  const [busy, setBusy] = useState(false);
  useLayoutEffect(() => () => active.current?.abort(), []);
  const run = async () => {
    if (active.current || client.state !== "ready") return;
    const request = new AbortController();
    active.current = request;
    const welcome = client.welcomeCount;
    const current = () => !request.signal.aborted && client.state === "ready" && client.welcomeCount === welcome;
    setAnswers([]);
    setBusy(true);
    const next: Answer[] = [];
    for (const { id, path, expect } of right ? [left, right] : [left]) {
      if (!current()) return;
      try {
        const report = await client.call("lsp.semantic", { id, path, expect }, { signal: request.signal });
        next.push(
          report.id === id &&
            report.path === path &&
            (report.reason ||
              (report.workPath && safe(report.workPath) && report.base && report.projectId && report.basePath))
            ? report
            : { id, path, reason: "changed" },
        );
      } catch {
        next.push({ id, path, reason: "unavailable" });
      }
      if (!current()) return;
      setAnswers([...next]);
    }
    active.current = null;
    setBusy(false);
  };
  const [a, b] = answers;
  return (
    <section className={s.panel} aria-label="작업 심볼 비교">
      <div className={s.line}>
        <Button size="sm" onClick={run} disabled={state !== "ready" || busy}>
          심볼 비교
        </Button>
        {busy && (
          <Button
            size="sm"
            onClick={() => {
              active.current?.abort();
              active.current = null;
              setBusy(false);
              setAnswers([]);
            }}
          >
            비교 취소
          </Button>
        )}
        <span className={s.note}>선택하면 각 작업 폴더에서 설치된 언어 서버를 잠시 실행합니다.</span>
      </div>
      <div role="status">
        {state !== "ready" ? "연결 후 다시 확인하세요." : busy ? "심볼을 확인하는 중…" : null}
        {a?.reason === null && b?.reason === null && <Overlap left={a} right={b} />}
      </div>
      {answers.map((report) => (
        <div className={s.group} key={JSON.stringify([report.id, report.path])}>
          <strong>
            작업 {numbered(report.id)} · {numbered(report.path)}
          </strong>
          {report.reason === null ? (
            <Changes report={report} onOpen={onOpen} />
          ) : (
            <span role="status">{reasons[report.reason]} 파일 변경을 확인하세요.</span>
          )}
        </div>
      ))}
    </section>
  );
}

// A changed task, comparison fingerprint or connection must not inherit old results or start a server.
export function SemanticComparison(props: Props) {
  const { state, generation, client } = useRpcSession();
  const { left, right } = props;
  const key = JSON.stringify([
    left.id,
    left.path,
    left.expect,
    right?.id,
    right?.path,
    right?.expect,
    state,
    generation,
    client.welcomeCount,
  ]);
  return <View key={key} {...props} />;
}
