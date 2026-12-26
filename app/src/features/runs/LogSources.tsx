import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type {
  ContainerInfo,
  ContainersResult,
  LogSource,
  Overview,
  OverviewQuery,
  Run,
  RunOwner,
  RunsResult,
} from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { Button } from "../../ui";
import { useKept } from "../../workbench/kept";
import { useProjectList } from "../projects/ProjectData";
import s from "./LogView.module.css";
import { sourceKey } from "./model";
import { ownerKey } from "./overview";
import { ownerOf, projectOf, runsOf } from "./owner";
import { runStateLabel } from "./runPresentation";

function sourceLabel(item: Run | ContainerInfo) {
  return "defId" in item ? `${item.defId} (${item.id.slice(0, 8)})` : `컨테이너: ${item.name}`;
}

/** The live runs of the overview, then the latest 30; a schedule's runs are in its task's row. */
function runChoices(overview: Overview | undefined, recent: RunsResult | undefined): Run[] {
  const live = (overview?.rows ?? [])
    .filter((row) => row.group !== "schedule")
    .flatMap((row) => [...(row.run ? [row.run] : []), ...row.others])
    .map((item) => item.run);
  const ids = new Set(live.map((run) => run.id));
  return [...live, ...(recent?.items ?? []).filter((run) => !ids.has(run.id))];
}

export function LogSources({
  sources,
  owner,
  onAdd,
  onRemove,
}: {
  sources: LogSource[];
  /** Whose runs are offered; without an owner everybody's. */
  owner?: RunOwner;
  onAdd: (source: LogSource) => void;
  onRemove: (source: LogSource) => void;
}) {
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<LogSource["kind"]>("run");
  const [value, setValue] = useState("");
  const [picked, setPicked] = useState<{ id: string; whose?: string }>();
  // Kept with the added sources: without them their IDs would show instead of their names.
  const [labels, setLabels] = useKept<Record<string, string>>("log-source-labels", {});
  const qc = useQueryClient();
  const whose = owner && ownerKey(owner);
  const runKey = ["runtime.runs", { ...runsOf(owner), limit: 30 }] as const;
  const containerKey = ["runtime.containers", {}] as const;
  const overviewQuery: OverviewQuery = {
    scope: !owner ? { kind: "all" } : owner.kind === "personal" ? { kind: "unlinked" } : owner,
    text: null,
    kinds: [],
    states: ["live"],
    cursor: null,
  };
  const overviewKey = ["runtime.overview", overviewQuery] as const;
  // An open form in a hidden window reads nothing.
  const visible = usePageVisible(adding);
  const choosingRun = visible && adding && kind === "run";
  const runs = useRpcQuery(...runKey, { enabled: choosingRun });
  useTopicInvalidation("runtime.changed", [runKey]);
  const overview = useRpcQuery(...overviewKey, { enabled: choosingRun });
  useTopicInvalidation("runtime.changed", [overviewKey], { paced: true });
  const projects = useProjectList(choosingRun && !owner);
  const containers = useRpcQuery(...containerKey, {
    enabled: adding && kind === "container",
    // The run list may be another section's: the choice reads on its own.
    refetchInterval: 5000,
  });
  const runItems = runChoices(overview.data, runs.data);
  // Over every owner, a definition ID alone does not say whose run it is.
  const ownerName = (run: Run) => {
    if (owner) return "";
    const id = projectOf(ownerOf(run));
    return `${projects.data?.items.find((item) => item.id === id)?.name ?? id ?? "개인"} · `;
  };
  const containerItems = containers.data?.items ?? [];
  const labelFor = (source: LogSource) => {
    const key = sourceKey(source);
    if (labels[key]) return labels[key];
    const match =
      source.kind === "run"
        ? runItems.find((item) => item.id === source.runId)
        : source.kind === "container"
          ? containerItems.find((item) => item.id === source.id)
          : undefined;
    return match ? sourceLabel(match) : key;
  };
  const pick = (id: string) => {
    setPicked(id ? { id, whose } : undefined);
    if (id) setValue("");
  };
  // Forget a removed choice even if the same ID returns in a later snapshot.
  const options = kind === "run" ? runItems : containerItems;
  if (picked && (picked.whose !== whose || !options.some((item) => item.id === picked.id))) setPicked(undefined);
  const trimmed = (picked?.id ?? value).trim();
  const canAdd = !!trimmed && sources.length < 8;
  return (
    <div className={s.sources}>
      {sources.map((source) => {
        const key = sourceKey(source);
        const display = labelFor(source);
        return (
          <span key={key} className={s.source} title={key}>
            {display}
            <Button size="sm" variant="ghost" aria-label={`${key} 소스 제거`} onClick={() => onRemove(source)}>
              ×
            </Button>
          </span>
        );
      })}
      <Button
        size="sm"
        aria-expanded={adding}
        disabled={sources.length >= 8}
        onClick={() => {
          if (adding) {
            setPicked(undefined);
            setValue("");
          }
          setAdding(!adding);
        }}
      >
        소스 추가
      </Button>
      {adding && (
        <form
          className={s.toolbar}
          onSubmit={(event) => {
            event.preventDefault();
            if (!canAdd) return;
            // React Query may have committed a replacement list before the next render.
            const match =
              kind === "run"
                ? runChoices(qc.getQueryData<Overview>(overviewKey), qc.getQueryData<RunsResult>(runKey)).find(
                    (item) => item.id === trimmed,
                  )
                : kind === "container"
                  ? qc.getQueryData<ContainersResult>(containerKey)?.items.find((item) => item.id === trimmed)
                  : undefined;
            if (picked && !match) {
              setPicked(undefined);
              return;
            }
            const next: LogSource =
              kind === "run"
                ? { kind, runId: trimmed }
                : kind === "file"
                  ? { kind, path: trimmed }
                  : { kind, id: trimmed };
            if (match) setLabels((old) => ({ ...old, [sourceKey(next)]: sourceLabel(match) }));
            onAdd(next);
            setValue("");
            setPicked(undefined);
            setAdding(false);
          }}
        >
          <select
            aria-label="소스 종류"
            value={kind}
            onChange={(event) => {
              setKind(event.target.value as LogSource["kind"]);
              setPicked(undefined);
              setValue("");
            }}
          >
            <option value="run">실행</option>
            <option value="file">파일</option>
            <option value="container">컨테이너</option>
          </select>
          {kind === "run" && runItems.length > 0 && (
            <select aria-label="실행 선택" value={picked?.id ?? ""} onChange={(event) => pick(event.target.value)}>
              <option value="">직접 입력…</option>
              {runItems.map((run) => (
                <option key={run.id} value={run.id}>
                  {ownerName(run)}
                  {run.defId} · {runStateLabel[run.state]} · {run.id.slice(0, 8)}
                </option>
              ))}
            </select>
          )}
          {kind === "container" && containerItems.length > 0 && (
            <select aria-label="컨테이너 선택" value={picked?.id ?? ""} onChange={(event) => pick(event.target.value)}>
              <option value="">직접 입력…</option>
              {containerItems.map((container) => (
                <option key={container.id} value={container.id}>
                  {container.name} · {container.state}
                </option>
              ))}
            </select>
          )}
          {!picked && (
            <input
              aria-label="소스 경로 또는 ID"
              value={value}
              onChange={(event) => setValue(event.target.value)}
              placeholder={kind === "file" ? "/var/log/파일.log" : "실행 또는 컨테이너 ID"}
            />
          )}
          <Button type="submit" size="sm" disabled={!canAdd}>
            추가
          </Button>
          {kind === "run" && overview.isError && <p role="status">실행 중인 것을 읽지 못했습니다.</p>}
          {kind === "run" && runs.isError && <p role="status">최근 실행을 읽지 못했습니다.</p>}
        </form>
      )}
    </div>
  );
}
