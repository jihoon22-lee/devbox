/**
 * 준비된 MCP 연결의 목록(도구·리소스·프롬프트)과 호출. 인자 JSON은 입력한 글자 그대로 보낸다(데몬이 객체·크기를
 * 검사한다). 결과는 데몬이 비밀 값을 가린 JSON이며 최근 것이 위다.
 */
import type { McpList } from "../../../../rpc/gen/rpc";
import { Button } from "../../../../ui";
import { useKept } from "../../../../workbench/kept";
import s from "../Api.module.css";
import { busy, type McpState, type Pending } from "./session";
import type { McpRequest } from "./useMcpSession";

const LISTS: { what: McpList; label: string }[] = [
  { what: "tools", label: "도구" },
  { what: "resources", label: "리소스" },
  { what: "prompts", label: "프롬프트" },
];

const pretty = (json: string) => {
  try {
    return JSON.stringify(JSON.parse(json), null, 2);
  } catch {
    return json;
  }
};

export function McpCatalog({
  scope = 0,
  state,
  send,
  cancel,
}: {
  /** The connection the choices belong to. */
  scope?: number;
  state: McpState;
  send: (input: McpRequest, pending: Pending) => void;
  cancel: (id: string) => void;
}) {
  const [what, setWhat] = useKept<McpList>(`mcp.what:${scope}`, "tools");
  const [selected, setSelected] = useKept<string | null>(`mcp.selected:${scope}`, null);
  const [args, setArgs] = useKept(`mcp.args:${scope}`, "{}");
  const offline = state.status !== "ready";
  const listing = busy(state, { kind: "list", what });
  const items = state[what];
  const item = items.find((i) => i.name === selected) ?? null;
  const list = (next: McpList, cursor: string | null) =>
    send({ type: "list", what: next, cursor }, { kind: "list", what: next, append: cursor !== null });

  function choose(next: McpList) {
    setWhat(next);
    setSelected(null);
    if (state[next].length === 0) list(next, null);
  }

  function run() {
    if (!item) return;
    if (what === "tools")
      send({ type: "call", name: item.name, argumentsJson: args }, { kind: "call", label: item.name });
    else if (what === "prompts")
      send({ type: "getPrompt", name: item.name, argumentsJson: args }, { kind: "call", label: item.name });
    else send({ type: "read", uri: item.name }, { kind: "call", label: item.name });
  }

  const action = what === "tools" ? "도구 호출" : what === "prompts" ? "프롬프트 가져오기" : "리소스 읽기";
  return (
    <div>
      <div className={s.bar} role="toolbar" aria-label="MCP 목록">
        {LISTS.map((l) => (
          <Button
            key={l.what}
            size="sm"
            variant={l.what === what ? "primary" : "ghost"}
            aria-pressed={l.what === what}
            onClick={() => choose(l.what)}
          >
            {l.label}
          </Button>
        ))}
        <Button size="sm" variant="ghost" disabled={offline || listing} onClick={() => list(what, null)}>
          새로고침
        </Button>
      </div>
      <div role="listbox" aria-label="MCP 항목" className={s.tree} data-inline>
        {items.map((i) => (
          <div
            key={i.name}
            role="option"
            tabIndex={0}
            aria-selected={i.name === selected}
            className={s.treeItem}
            onClick={() => setSelected(i.name)}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                setSelected(i.name);
              }
            }}
          >
            {i.name}
            {i.description && <span className={s.muted}> {i.description}</span>}
          </div>
        ))}
      </div>
      {state.next[what] && (
        <Button
          size="sm"
          variant="ghost"
          disabled={offline || listing}
          onClick={() => list(what, state.next[what] ?? null)}
        >
          더 보기
        </Button>
      )}
      {item && what !== "resources" && (
        <textarea
          className={`${s.input} ${s.mono}`}
          aria-label={what === "tools" ? "도구 인자 JSON" : "프롬프트 인자 JSON"}
          value={args}
          onChange={(event) => setArgs(event.target.value)}
        />
      )}
      {item && (
        <Button variant="primary" disabled={offline || busy(state, { kind: "call", label: item.name })} onClick={run}>
          {action}
        </Button>
      )}
      {Object.entries(state.pending).map(([id, pending]) => {
        const label =
          pending.kind === "call" ? pending.label : `${LISTS.find((l) => l.what === pending.what)?.label} 목록`;
        return (
          <div key={id} className={s.bar}>
            <span>
              {label} · {pending.cancelling ? "취소 요청 중" : "응답 대기 중"}
            </span>
            <Button
              size="sm"
              variant="ghost"
              aria-label={`${label} 요청 취소`}
              disabled={offline || pending.cancelling}
              onClick={() => cancel(id)}
            >
              요청 취소
            </Button>
          </div>
        );
      })}
      {state.results.length > 0 && (
        <section role="region" aria-label="MCP 결과">
          {state.results.map((r) => (
            <div key={r.id}>
              <h4>{r.label}</h4>
              {r.cancelled ? (
                <p className={s.muted}>
                  취소 요청으로 응답 대기 중단{r.uncertain && " · 서버에서 이미 실행했을 수 있습니다."}
                </p>
              ) : r.uncertain ? (
                <p className={s.muted}>
                  응답 대기 취소 · 실행 여부 확인 필요 {r.error}. 자동으로 다시 보내지 않습니다.
                </p>
              ) : r.error ? (
                <p className={s.muted}>오류 {r.error}</p>
              ) : (
                <pre className={s.mono}>{pretty(r.json ?? "")}</pre>
              )}
            </div>
          ))}
        </section>
      )}
    </div>
  );
}
