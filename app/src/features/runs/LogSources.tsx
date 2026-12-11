import { useState } from "react";
import type { LogSource } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Button } from "../../ui";
import s from "./LogView.module.css";
import { sourceKey } from "./model";
import { runStateLabel } from "./runPresentation";

export function LogSources({
  sources,
  projectId,
  onAdd,
  onRemove,
}: {
  sources: LogSource[];
  projectId?: string;
  onAdd: (source: LogSource) => void;
  onRemove: (source: LogSource) => void;
}) {
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<LogSource["kind"]>("run");
  const [value, setValue] = useState("");
  const [picked, setPicked] = useState("");
  const [labels, setLabels] = useState<Record<string, string>>({});
  const runs = useRpcQuery(
    "runtime.runs",
    { projectId: projectId ?? null, limit: 30 },
    { enabled: adding && kind === "run" },
  );
  const containers = useRpcQuery("runtime.containers", {}, { enabled: adding && kind === "container" });
  const runItems = runs.data?.items ?? [];
  const containerItems = containers.data?.items ?? [];
  const labelFor = (source: LogSource) => {
    const key = sourceKey(source);
    if (labels[key]) return labels[key];
    if (source.kind === "run") {
      const match = runItems.find((item) => item.id === source.runId);
      if (match) return `${match.defId} (${match.id.slice(0, 8)})`;
    }
    if (source.kind === "container") {
      const match = containerItems.find((item) => item.id === source.id);
      if (match) return `컨테이너: ${match.name}`;
    }
    return key;
  };
  const showManualInput = kind === "file" || picked === "";
  const effectiveValue = kind === "file" || picked === "" ? value : picked;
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
            setPicked("");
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
            const trimmed = effectiveValue.trim();
            if (!trimmed || sources.length >= 8) return;
            const next: LogSource =
              kind === "run"
                ? { kind, runId: trimmed }
                : kind === "file"
                  ? { kind, path: trimmed }
                  : { kind, id: trimmed };
            if (kind === "run") {
              const match = runItems.find((item) => item.id === trimmed);
              if (match)
                setLabels((old) => ({ ...old, [sourceKey(next)]: `${match.defId} (${match.id.slice(0, 8)})` }));
            } else if (kind === "container") {
              const match = containerItems.find((item) => item.id === trimmed);
              if (match) setLabels((old) => ({ ...old, [sourceKey(next)]: `컨테이너: ${match.name}` }));
            }
            onAdd(next);
            setValue("");
            setPicked("");
            setAdding(false);
          }}
        >
          <select
            aria-label="소스 종류"
            value={kind}
            onChange={(event) => {
              setKind(event.target.value as LogSource["kind"]);
              setPicked("");
              setValue("");
            }}
          >
            <option value="run">실행</option>
            <option value="file">파일</option>
            <option value="container">컨테이너</option>
          </select>
          {kind === "run" && runItems.length > 0 && (
            <select
              aria-label="실행 선택"
              value={picked}
              onChange={(event) => {
                setPicked(event.target.value);
                if (event.target.value) setValue("");
              }}
            >
              <option value="">직접 입력…</option>
              {runItems.map((run) => (
                <option key={run.id} value={run.id}>
                  {run.defId} · {runStateLabel[run.state]} · {run.id.slice(0, 8)}
                </option>
              ))}
            </select>
          )}
          {kind === "container" && containerItems.length > 0 && (
            <select
              aria-label="컨테이너 선택"
              value={picked}
              onChange={(event) => {
                setPicked(event.target.value);
                if (event.target.value) setValue("");
              }}
            >
              <option value="">직접 입력…</option>
              {containerItems.map((container) => (
                <option key={container.id} value={container.id}>
                  {container.name} · {container.state}
                </option>
              ))}
            </select>
          )}
          {showManualInput && (
            <input
              aria-label="소스 경로 또는 ID"
              value={value}
              onChange={(event) => setValue(event.target.value)}
              placeholder={kind === "file" ? "/var/log/파일.log" : "실행 또는 컨테이너 ID"}
            />
          )}
          <Button type="submit" size="sm" disabled={!effectiveValue.trim()}>
            추가
          </Button>
        </form>
      )}
    </div>
  );
}
