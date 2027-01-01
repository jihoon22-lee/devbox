import type { ReactNode } from "react";
import type { RpcError } from "../../rpc/client";
import type { UnitsResult, UnitsUnavailableReason, UserUnitInfo } from "../../rpc/gen/rpc";
import { Badge, Banner } from "../../ui";
import { ResourceButton } from "./TaskResources";

type UnitState = Pick<UserUnitInfo, "loadState" | "activeState" | "subState">;

/** The run-state word for systemd's states, and systemd's own words. No word: only the latter say it. */
function stateParts({ loadState, activeState, subState }: UnitState): [word: string | undefined, systemd: string] {
  const states = `${activeState}/${subState}`;
  // A mask is the user's own decision; only `error` and `bad-setting` say the file is broken.
  if (loadState === "masked") return ["막아 둠", "masked"];
  if (loadState === "error" || loadState === "bad-setting") return ["unit 파일 오류", loadState];
  if (loadState === "not-found") return ["unit 파일 없음", "not-found"];
  if (loadState !== "loaded") return [loadState, states];
  const word =
    activeState === "failed"
      ? "실패"
      : activeState === "inactive"
        ? "중지됨"
        : activeState === "activating"
          ? subState === "auto-restart"
            ? "재시작 중"
            : "시작 중"
          : activeState === "deactivating"
            ? "중지 중"
            : activeState === "active"
              ? ({ running: "실행 중", waiting: "대기 중", exited: "종료" }[subState] ?? "켜짐")
              : undefined;
  return [word, states];
}

export const unitStateWord = (unit: UnitState) => stateParts(unit)[0];

export function unitStateLabel(unit: UnitState): string {
  const [word, systemd] = stateParts(unit);
  return word ? `${word} (${systemd})` : systemd;
}

/** What a failed read of the units says, and what to do next when its cause is known. */
export function unitsReadError(error: RpcError): { title: string; next?: ReactNode } {
  // The code's central message is shared by every observation; here its cause is the user manager.
  if (error.code !== "observe.source_unavailable") return { title: "사용자 서비스를 불러오지 못했습니다" };
  return {
    title: "systemd 사용자 관리자가 제때 답하지 않았거나 답을 읽지 못해 사용자 서비스를 불러오지 못했습니다",
    next: (
      <span>
        다시 시도하고, 계속되면 터미널에서 <code>systemctl --user status</code>를 확인하세요.
      </span>
    ),
  };
}

export function UnitsUnavailable({ reason }: { reason?: UnitsUnavailableReason }) {
  return (
    <Banner tone="info">
      {reason === "cliMissing" ? (
        <>
          <code>systemctl</code>을 찾지 못해 사용자 서비스를 볼 수 없습니다. WSL 배포판에서 systemd를 켰는지 확인하세요.
        </>
      ) : (
        <>
          systemd 사용자 관리자에 연결하지 못해 사용자 서비스를 볼 수 없습니다. 터미널에서{" "}
          <code>systemctl --user status</code>가 되는지 확인하세요.
        </>
      )}
    </Banner>
  );
}

function nextRun(unit: UserUnitInfo) {
  const at = unit.nextElapseMs === undefined ? undefined : new Date(unit.nextElapseMs);
  if (!at || Number.isNaN(at.getTime())) return "—";
  return <time dateTime={at.toISOString()}>{at.toLocaleString("ko-KR")}</time>;
}
/** Read-only: the user's own systemd user units. Nothing here acts on a unit. */
export function UserUnits({ result, projectId }: { result: UnitsResult; projectId?: string }) {
  if (!result.available) return <UnitsUnavailable reason={result.reason} />;
  const groupByProject = projectId !== undefined && !result.projectsUnavailable;
  const mine = (unit: UserUnitInfo) => groupByProject && unit.projectId === projectId;
  // The current project's units first; the listing's order is kept inside each group.
  const ordered = [...result.items].sort((a, b) => Number(mine(b)) - Number(mine(a)));
  return (
    <>
      <p role="note">
        Devbox가 시작하지 않은, <code>~/.config/systemd/user</code>의 서비스와 타이머를 보여 주기만 합니다. 사용자
        관리자가 불러온 것(실행 중이거나 실패한 것, 켜 둔 것, 타이머처럼 다른 unit이 시작하는 것)만 나오고, 켜 두지도
        시작하지도 않은 unit 파일은 나오지 않습니다. 시작·중지·수정은 터미널에서 <code>systemctl --user</code>로 합니다.
      </p>
      {result.projectsUnavailable && <p>프로젝트 목록을 읽지 못해 서비스와 타이머의 소속을 표시할 수 없습니다.</p>}
      {result.truncated && <p>서비스와 타이머가 많아 일부만 표시합니다.</p>}
      {ordered.length === 0 ? (
        <p>
          표시할 사용자 서비스가 없습니다. <code>~/.config/systemd/user</code>에 unit 파일을 두고{" "}
          <code>systemctl --user</code>로 시작하거나 켜 두면 여기에 나옵니다.
        </p>
      ) : (
        <>
          {groupByProject && (
            <p>작업 폴더가 현재 프로젝트 안인 서비스와 그 서비스를 시작하는 타이머를 먼저 표시합니다.</p>
          )}
          <table>
            <thead>
              <tr>
                <th>이름</th>
                <th>종류</th>
                <th>상태</th>
                <th>다음 실행</th>
                <th>설명</th>
              </tr>
            </thead>
            <tbody>
              {ordered.map((unit) => (
                <tr key={unit.name}>
                  <td>
                    {unit.name}
                    {mine(unit) && (
                      <>
                        {" "}
                        <Badge tone="info">현재 프로젝트</Badge>
                      </>
                    )}
                  </td>
                  <td>
                    {unit.kind === "timer" ? "타이머" : "서비스"}
                    {unit.triggers && ` → ${unit.triggers}`}
                  </td>
                  <td>{unitStateLabel(unit)}</td>
                  <td>{nextRun(unit)}</td>
                  <td>
                    <span>{unit.description || "—"}</span>
                    {unit.kind === "service" && (
                      <ResourceButton target={{ kind: "unit", id: unit.name }} label={unit.name} />
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </>
  );
}
