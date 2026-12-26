import { hashKey } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { Definition, DefinitionList, ScheduleStatus } from "../../rpc/gen/rpc";
import { useRpc } from "../../rpc/RpcProvider";
import { Banner } from "../../ui";
import { schedulesReaching } from "./dependents";
import { liveRun } from "./runPresentation";

/** What saving a personal task or service means for the schedules that start it and for a run of it. */
export function SavedEffects({
  opened,
  saved,
  list,
}: {
  /** The definition as it was when its window opened. */
  opened?: Definition;
  saved: Definition;
  list: DefinitionList;
}) {
  const { id } = saved.def;
  const edited = !!opened && hashKey([opened.def]) !== hashKey([saved.def]);
  const names = schedulesReaching(list.defs, id);
  const client = useRpc();
  const [answer, setAnswer] = useState<{ saved: Definition; items: ScheduleStatus[] }>();
  const needed = names.length > 0;
  // Only a reply to this save can say which schedules will run, even if a filter hides their rows.
  useEffect(() => {
    if (!needed) return;
    const read = new AbortController();
    void client
      .call("runtime.schedules", { owner: { kind: "personal" } }, { signal: read.signal })
      .then(({ items }) => {
        if (!read.signal.aborted) setAnswer({ saved, items });
      })
      .catch(() => {}); // Keep the list of affected schedules without guessing their status.
    return () => read.abort();
  }, [client, needed, saved]);
  const status = (name: string) =>
    answer?.saved === saved ? answer.items.find((item) => item.id === name)?.consent : undefined;
  const unknown = names.filter((name) => !status(name));
  const unavailable = names.filter((name) => status(name) === "unavailable");
  const waiting = names.filter((name) => status(name) === "changed");
  return (
    <>
      {unknown.length > 0 && (
        <Banner tone="info">
          이 작업을 쓰는 예약: {unknown.map((name) => `‘${name}’`).join(", ")}. 실행 여부는 예약 행에서 확인해 주세요.
        </Banner>
      )}
      {unavailable.length > 0 && (
        <Banner tone="warn">
          폴더를 열 수 없어 기다리는 예약: {unavailable.map((name) => `‘${name}’`).join(", ")}. 확인한 폴더가 다시
          열리면 다음 예약 시각부터 자동으로 실행합니다.
        </Banner>
      )}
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
