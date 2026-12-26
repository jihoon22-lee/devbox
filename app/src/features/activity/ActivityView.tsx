import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Tabs } from "../../ui";
import { startedHere } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { noteTarget } from "../notes/notePaths";
import { useNoteViews } from "../notes/noteViews";
import { ActivityDay } from "./ActivityDay";
import { ActivityWeek } from "./ActivityWeek";
import { ActivityControls } from "./Consent";
import { localDate } from "./dates";
import { useActivityStatus } from "./useActivityStatus";

const periods = [["activity.day"], ["activity.range"]] as const;

export function ActivityView() {
  const control = useActivityStatus();
  const { client, state, qc } = useRpcSession();
  useTopicInvalidation("activity.changed", periods);
  const [date, setDate] = useState(localDate);
  const [view, setView] = useState("day");
  const [noteBusy, setNoteBusy] = useState(false);
  const [noteError, setNoteError] = useState<string>();
  const busyRef = useRef(false);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      // Changes while this view is closed are not observed. Refresh on return, not in the background.
      for (const queryKey of periods) void qc.invalidateQueries({ queryKey, refetchType: "none" });
    };
  }, [qc]);
  const runNoteAction = async (kind: "daily" | "summary") => {
    if (busyRef.current) return;
    busyRef.current = true;
    setNoteBusy(true);
    setNoteError(undefined);
    const stayed = startedHere();
    try {
      const result =
        kind === "daily"
          ? await client.call("notes.daily", { date })
          : await client.call("notes.insert_summary", { date });
      if ("created" in result && result.created) useNoteViews.getState().settle(result.path, true);
      if (mountedRef.current) openTarget(noteTarget(result.path), stayed() ? {} : { show: "behind" });
    } catch (failure) {
      if (mountedRef.current) {
        const e = failure instanceof RpcError ? failure : new RpcError("internal");
        setNoteError(messageText(e.code, e.detail, e.diagnosticId));
      }
    } finally {
      busyRef.current = false;
      if (mountedRef.current) setNoteBusy(false);
    }
  };
  return (
    <div style={{ padding: "var(--space-3)", overflow: "auto" }}>
      <ActivityControls control={control} />
      {control.storage?.state === "storage_failed" && <p role="alert">저장 중단 · {control.storage.pending}건 대기</p>}
      <div
        style={{
          display: "flex",
          flexWrap: "wrap",
          alignItems: "center",
          gap: "var(--space-2)",
          margin: "var(--space-2) 0",
        }}
      >
        <label>
          활동 날짜{" "}
          <input
            type="date"
            value={date}
            onChange={(event) => {
              if (event.target.value) setDate(event.target.value);
            }}
          />
        </label>
        <Button size="sm" disabled={noteBusy || state !== "ready"} onClick={() => void runNoteAction("daily")}>
          이 날짜 기록 열기
        </Button>
        <Button size="sm" disabled={noteBusy || state !== "ready"} onClick={() => void runNoteAction("summary")}>
          이 날짜 요약 넣기
        </Button>
      </div>
      {noteError && <p role="alert">{noteError}</p>}
      <Tabs
        label="활동 기간"
        items={[
          { id: "day", label: "일" },
          { id: "week", label: "주" },
        ]}
        active={view}
        onSelect={setView}
      />
      {view === "day" ? <ActivityDay date={date} /> : <ActivityWeek date={date} />}
    </div>
  );
}
