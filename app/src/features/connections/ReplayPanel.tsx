import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ReplayTurn } from "../../rpc/gen/rpc";
import { useRpc } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import { codeOf, HIDDEN } from "../agents/chat/unseen";
import { downloadTextResult } from "../tools/transforms/frame/ToolActions";
import s from "./Replay.module.css";
import { type Recording, recording } from "./ReplaySteps";

export type ReplayProps = { query: ReplayTurn; valid(): boolean };
type PlayerProps = ReplayProps & { data: Recording; updated: boolean; replace(value?: Recording): void };
const readable = (text: string) => text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!));

function Player({ data, valid, query, updated, replace }: PlayerProps) {
  const client = useRpc();
  const active = useRef<AbortController | undefined>(undefined);
  const warning = useRef<HTMLParagraphElement>(null);
  const [checking, check] = useState(false);
  const [at, seek] = useState(0);
  const [running, play] = useState(false);
  const [notice, report] = useState("");
  const [inspect, toggle] = useState(false);
  const last = data.steps.length - 1;
  const current = data.steps[at]!;
  const playing = running && at < last;
  const text = useMemo(() => readable(current.text), [current]);
  const preview = useMemo(() => (inspect ? readable(data.json) : undefined), [inspect, data.json]);

  useLayoutEffect(() => {
    if (updated) warning.current?.focus();
    return () => {
      active.current?.abort();
      active.current = undefined;
    };
  }, [updated]);

  useEffect(() => {
    if (!playing) return;
    const timer = window.setTimeout(() => seek(at + 1), 1400);
    return () => window.clearTimeout(timer);
  }, [at, playing]);

  const jump = (position: number) => {
    play(false);
    seek(Math.min(last, Math.max(0, position)));
  };
  const press = () => {
    if (composing()) return;
    if (at === last) seek(0);
    play(!playing);
  };
  const save = async () => {
    if (!valid() || composing() || active.current) return;
    play(false);
    report("");
    const job = new AbortController();
    active.current = job;
    check(true);
    try {
      // Another row may have changed while the selected row stayed put.
      // Re-read the entire turn with the daemon's current secret filter.
      const latest = await client.call("connections.replay", query, { signal: job.signal });
      if (job.signal.aborted || !valid()) return;
      const checked = recording(latest);
      if (!checked || checked.comparable !== data.comparable) {
        replace(checked);
        return;
      }
      try {
        // Export the exact preview, including the IDs shown to the reader.
        downloadTextResult(data.json, "ag-ui-replay.json");
        report("JSON 파일 저장을 요청했습니다.");
      } catch {
        report("JSON 파일을 저장하지 못했습니다.");
      }
    } catch {
      if (!job.signal.aborted) replace();
    } finally {
      if (active.current === job) {
        active.current = undefined;
        check(false);
      }
    }
  };
  return (
    <div className={s.stack}>
      {updated && !checking && !notice && (
        <p role="alert" ref={warning} tabIndex={-1}>
          회차 기록이나 가려진 내용이 바뀌어 저장하지 않았습니다. 새 미리보기를 확인한 뒤 다시 내보내세요.
        </p>
      )}
      <div className={s.controls}>
        <Button size="sm" disabled={at === 0} onClick={() => jump(at - 1)}>
          이전 단계
        </Button>
        <Button size="sm" variant="primary" disabled={last === 0} onClick={press}>
          {playing ? "일시정지" : at === last ? "다시 재생" : "재생"}
        </Button>
        <Button size="sm" disabled={at === last} onClick={() => jump(at + 1)}>
          다음 단계
        </Button>
        <span className={s.position} role="status" aria-atomic="true">
          {at + 1} / {data.steps.length} · {current.label}
        </span>
      </div>
      <input
        className={s.track}
        type="range"
        aria-label="재생 위치"
        aria-valuetext={[at + 1, "단계 · ", current.label].join("")}
        value={at + 1}
        min={1}
        max={data.steps.length}
        disabled={last === 0}
        onChange={(event) => jump(event.currentTarget.valueAsNumber - 1)}
      />
      <div className={s.frame}>
        <h3>{current.label}</h3>
        <pre key={at} dir="auto">
          {text || "(내용 없음)"}
        </pre>
        {current.text !== text && <p>보이지 않는 문자를 번호로 표시했습니다.</p>}
      </div>
      <details
        onToggle={(event) => {
          toggle(event.currentTarget.open);
          if (event.currentTarget.open) play(false);
        }}
      >
        <summary>전체 이벤트 JSON 확인</summary>
        {preview && <pre>{preview}</pre>}
      </details>
      <p className={s.hint}>
        이 회차의 지시와 답변이 파일에 포함됩니다. 저장하기 전에 민감한 내용이 남아 있는지 확인하세요.
      </p>
      <div className={s.controls}>
        <Button onClick={() => void save()} disabled={checking}>
          JSON 내보내기
        </Button>
        {checking && <span role="status">회차와 가린 내용을 다시 확인하는 중…</span>}
        {notice && <span role="status">{notice}</span>}
      </div>
    </div>
  );
}

export default function ReplayPanel({ query, valid }: ReplayProps) {
  const client = useRpc();
  const [data, set] = useState<Recording | null>();
  const [revision, bump] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    const signal = controller.signal;
    void client.call("connections.replay", query, { signal }).then(
      (result) => {
        if (!signal.aborted) set(recording(result) ?? null);
      },
      () => {
        if (!signal.aborted) set(null);
      },
    );
    return () => controller.abort();
  }, [client, query]);

  if (data === undefined) return <p role="status">회차 기록을 확인하는 중…</p>;
  if (!data)
    return (
      <p role="alert">
        완료된 회차 기록을 읽을 수 없습니다. 회차가 끝났는지, 기록이 바뀌거나 너무 크지 않은지 확인하세요.
      </p>
    );
  return (
    <Player
      key={revision}
      data={data}
      query={query}
      valid={valid}
      updated={revision > 0}
      replace={(next) => {
        set(next ?? null);
        bump((n) => n + 1);
      }}
    />
  );
}
