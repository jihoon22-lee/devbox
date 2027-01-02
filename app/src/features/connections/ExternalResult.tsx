import { useId, useMemo, useRef, useState } from "react";
import type { ExternalSnapshot, ExternalTask } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { codeOf, HIDDEN, shown } from "../agents/chat/unseen";
import { SurfaceButton, SurfaceHost } from "../agents/structured/SurfaceButton";
import s from "./ExternalResult.module.css";

type Kind = ExternalSnapshot["events"][number]["kind"] | "artifact";
const labels: Record<Kind, string> = {
  user: "사용자",
  answer: "답변",
  reasoning: "추론",
  tool: "도구 호출",
  toolResult: "도구 결과",
  plan: "계획",
  state: "상태",
  progress: "진행",
  error: "오류",
  system: "시스템",
  artifact: "산출물",
};

function Identifiers({ snapshot }: { snapshot: ExternalSnapshot }) {
  const ids = [
    ["원격 작업 ID", snapshot.remoteId],
    ["문맥 ID", snapshot.contextId],
    ["대화 ID", snapshot.threadId],
    ["실행 ID", snapshot.runId],
  ] as const;
  if (!ids.some(([, value]) => value)) return null;
  return (
    <dl className={s.ids}>
      {ids.map(([label, value]) =>
        value ? (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{shown(value)}</dd>
          </div>
        ) : null,
      )}
    </dl>
  );
}

// Limit the initial DOM even when one response is a very long line of JSON.
function preview(text: string) {
  let lines = 1;
  let offset = 0;
  for (const char of text) {
    if ((char === "\n" && ++lines > 14) || offset >= 1800) return text.slice(0, offset) + "…";
    offset += char.length;
  }
  return text;
}

function Body({ text, label, plain }: { text: string; label: string; plain: boolean }) {
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const short = useMemo(() => preview(text), [text]);
  const current = expanded ? text : short;
  const visible = useMemo(() => current.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!)), [current]);
  const action = expanded ? "접기" : "전체 보기";
  return (
    <>
      <pre id={id}>{visible}</pre>
      {visible !== current && <span className={s.hint}>보이지 않는 문자를 번호로 표시했습니다.</span>}
      {short !== text && (
        <Button
          size="sm"
          aria-expanded={expanded}
          aria-label={label + " " + action}
          aria-controls={id}
          onClick={() => setExpanded(!expanded)}
        >
          {action}
        </Button>
      )}
      {!plain && <SurfaceButton text={text} />}
    </>
  );
}

interface Item {
  key: string;
  kind: Kind;
  text: string;
  name: string | null;
  id: string | null;
  mime: string | null;
}

function rows(snapshot: ExternalSnapshot): { events: Item[]; artifacts: Item[] } {
  // A tool call and its result can have the same ID. Each occurrence is separately selectable.
  return {
    events: snapshot.events.map((event, index) => ({ ...event, key: "event-" + index, mime: null })),
    artifacts: snapshot.artifacts.map((item, index) => ({
      ...item,
      kind: "artifact",
      key: "artifact-" + index,
      id: null,
    })),
  };
}

function selectable(item: Item) {
  return !!item.text.trim() && item.mime !== "application/octet-stream";
}

function Entries({
  title,
  items,
  selected,
  toggle,
}: {
  title: string;
  items: Item[];
  selected: Set<string>;
  toggle: (key: string) => void;
}) {
  const titleId = useId();
  if (!items.length) return null;
  return (
    <div className={s.stack}>
      <h4 id={titleId}>
        {title} · {items.length}개
      </h4>
      <ol aria-labelledby={titleId} className={s.stack}>
        {items.map((item, index) => {
          const label = labels[item.kind] + " " + (index + 1);
          const checked = selected.has(item.key);
          return (
            <li key={item.key} className={s.entry} data-kind={item.kind} data-selected={checked}>
              <div className={s.heading}>
                <span className={s.index}>{index + 1}</span>
                <strong>{labels[item.kind]}</strong>
                {item.name && <bdi>{shown(item.name)}</bdi>}
                {item.id && <code>{shown(item.id)}</code>}
                {item.mime && <code>{shown(item.mime)}</code>}
                {selectable(item) && (
                  <label>
                    <input
                      type="checkbox"
                      checked={checked}
                      aria-label={label + " 선택"}
                      onChange={() => toggle(item.key)}
                    />
                    선택
                  </label>
                )}
              </div>
              {item.text ? (
                <Body
                  text={item.text}
                  label={label}
                  plain={item.mime === "text/uri-list" || item.mime === "application/octet-stream"}
                />
              ) : (
                <span className={s.hint}>
                  {item.kind === "user" ? "메시지 ID만 기록했습니다." : "본문이 없습니다."}
                </span>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
}

type Collect = (text: string) => void;

function Result({ snapshot, collect }: { snapshot: ExternalSnapshot; collect: Collect }) {
  const { events, artifacts } = useMemo(() => rows(snapshot), [snapshot]);
  const [selected, setSelected] = useState(() => new Set<string>());
  const claimed = useRef(false);
  const toggle = (key: string) => {
    claimed.current = false;
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };
  const take = () => {
    if (claimed.current || !selected.size) return;
    claimed.current = true;
    setSelected(new Set());
    collect(
      [...events, ...artifacts]
        .filter((item) => selected.has(item.key))
        .map((item) => item.text)
        .join("\n\n"),
    );
  };
  return (
    <SurfaceHost>
      <section aria-label="외부 작업 결과" className={s.stack}>
        <Identifiers snapshot={snapshot} />
        <Entries title="대화와 진행 기록" items={events} selected={selected} toggle={toggle} />
        <Entries title="산출물" items={artifacts} selected={selected} toggle={toggle} />
        {!events.length && !artifacts.length && <p className={s.hint}>표시할 기록이나 산출물이 없습니다.</p>}
        {(events.some(selectable) || artifacts.some(selectable)) && (
          <div className={s.actions}>
            <p className={s.hint}>선택한 항목의 원문 전체를 가져옵니다. 접힌 내용도 포함됩니다.</p>
            <span role="status">{selected.size}개 선택</span>
            <Button size="sm" disabled={!selected.size} onClick={() => setSelected(new Set())}>
              선택 해제
            </Button>
            <Button size="sm" disabled={!selected.size} onClick={take}>
              선택한 내용 가져오기
            </Button>
          </div>
        )}
      </section>
    </SurfaceHost>
  );
}

export function ExternalResult({ task, collect }: { task: ExternalTask; collect: Collect }) {
  // Same receipt on refetch keeps its selection. A changed snapshot resets checked rows,
  // expansion and the surface dialog together, even when remote IDs have been reused.
  const [seen, setSeen] = useState({ task, revision: 0 });
  if (seen.task !== task) {
    const changed = JSON.stringify(seen.task) !== JSON.stringify(task);
    setSeen({ task, revision: seen.revision + Number(changed) });
  }
  return <Result key={seen.revision} snapshot={task.snapshot} collect={collect} />;
}
