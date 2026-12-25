import { hashKey } from "@tanstack/react-query";
import type { Definition, DefinitionList, OverviewRow } from "../../rpc/gen/rpc";
import { Banner } from "../../ui";
import { schedulesReaching } from "./dependents";
import { liveRun } from "./runPresentation";

/** What saving a personal task or service means for the schedules that start it and for a run of it. */
export function SavedEffects({
  opened,
  saved,
  list,
  rows,
}: {
  /** The definition as it was when its window opened. */
  opened?: Definition;
  saved: Definition;
  list: DefinitionList;
  /** The rows of the run list, read again after a save. */
  rows?: readonly OverviewRow[];
}) {
  const { id } = saved.def;
  const edited = !!opened && hashKey([opened.def]) !== hashKey([saved.def]);
  // The daemon compares the content with the confirmed one. A row that a filter or the scope hides does not
  // say so; then every edit counts.
  const waits = (schedule: string) => {
    const use = rows?.find((row) => row.owner.kind === "personal" && row.schedule && row.id === schedule)?.schedule
      ?.consent;
    return use ? use === "changed" : edited;
  };
  const waiting = schedulesReaching(list.defs, id).filter(waits);
  return (
    <>
      {waiting.length > 0 && (
        <Banner tone="warn">
          이 변경을 확인할 때까지 실행하지 않는 예약: {waiting.map((schedule) => `‘${schedule}’`).join(", ")}. 목록의
          예약 행에서 확인해 주세요.
        </Banner>
      )}
      {edited && list.runs.some((run) => run.defId === id && liveRun(run)) && (
        <Banner tone="info">이미 실행 중인 것은 바꾸기 전 내용으로 계속합니다.</Banner>
      )}
    </>
  );
}
