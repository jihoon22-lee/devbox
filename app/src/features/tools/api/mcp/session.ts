/**
 * MCP 화면의 순수 로직(07b S5-5): `*.mcp.json` 읽기, 실행할 명령의 정확한 표시(셸 인용, env는 이름만),
 * 데몬 MCP 이벤트 → 화면 상태. 파일 형식 `{ version: 1, kind: "mcp", name, transport }`의 `transport`는 데몬
 * `profile::matches`가 찾는 모양과 같다(stdio `command`·`args`·`cwd`·`env`, HTTP `url`·`headers`).
 */
import type { McpEvent, McpInput, McpList, McpTransport, TlsOptions } from "../../../../rpc/gen/rpc";

export const MCP_FILE_SUFFIX = ".mcp.json";

export interface FileRow {
  name: string;
  value: string;
  enabled: boolean;
}
export type FileTransport =
  | { kind: "stdio"; command: string; args: string[]; cwd: string | null; env: FileRow[] }
  | { kind: "http"; url: string; headers: FileRow[]; tls: TlsOptions };
export interface McpFile {
  name: string;
  transport: FileTransport;
}

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const invalid = () => new Error("MCP 파일 형식이 올바르지 않습니다");

function rows(value: unknown): FileRow[] {
  if (value === undefined || value === null) return [];
  if (!Array.isArray(value)) throw invalid();
  return value.map((item) => {
    if (!isObject(item) || typeof item.name !== "string" || typeof item.value !== "string") throw invalid();
    return { name: item.name, value: item.value, enabled: item.enabled !== false };
  });
}

function tlsOf(value: unknown): TlsOptions {
  const tls = isObject(value) ? value : {};
  const path = (v: unknown) => (typeof v === "string" && v ? v : null);
  return {
    verify: tls.verify !== false,
    caPath: path(tls.caPath),
    clientCertPath: path(tls.clientCertPath),
    clientKeyPath: path(tls.clientKeyPath),
  };
}

export function parseMcpFile(text: string): McpFile {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw invalid();
  }
  if (!isObject(value) || value.version !== 1 || value.kind !== "mcp" || !isObject(value.transport)) throw invalid();
  const t = value.transport;
  const name = typeof value.name === "string" ? value.name : "MCP";
  if (t.kind === "stdio") {
    const args = t.args === undefined || t.args === null ? [] : t.args;
    if (typeof t.command !== "string" || !Array.isArray(args) || args.some((a) => typeof a !== "string"))
      throw invalid();
    if (t.cwd !== undefined && t.cwd !== null && typeof t.cwd !== "string") throw invalid();
    return {
      name,
      transport: { kind: "stdio", command: t.command, args, cwd: t.cwd ?? null, env: rows(t.env) },
    };
  }
  if (t.kind === "http" && typeof t.url === "string")
    return { name, transport: { kind: "http", url: t.url, headers: rows(t.headers), tls: tlsOf(t.tls) } };
  throw invalid();
}

/** 데몬 요청 모양. 꺼진 행은 보내지 않는다(데몬도 파일의 꺼진 행을 비교에서 뺀다). 값은 치환 전 그대로. */
export function toTransport(t: FileTransport): McpTransport {
  if (t.kind === "stdio")
    return {
      kind: "stdio",
      command: t.command,
      args: t.args,
      cwd: t.cwd,
      env: t.env.filter((r) => r.enabled).map(({ name, value }) => ({ name, value })),
    };
  return {
    kind: "http",
    url: t.url,
    headers: t.headers.flatMap((r, row) => (r.enabled ? [{ row, name: r.name, value: r.value }] : [])),
    tls: t.tls,
  };
}

const PLAIN = /^[A-Za-z0-9_./:=@%+,-]+$/;
const quote = (s: string) => (PLAIN.test(s) ? s : `'${s.replaceAll("'", `'\\''`)}'`);

/** 실행할 argv를 POSIX 셸 인용으로 정확히 보인다(빈 인자·공백·따옴표도 구분된다). */
export function commandLine(t: FileTransport): string {
  return t.kind === "stdio" ? [t.command, ...t.args].map(quote).join(" ") : t.url;
}

/** 검토 화면·확인 대화상자의 env: 켜진 행의 `이름=값`을 적힌 그대로(비밀 참조는 `{{secret:…}}`로, 풀지 않음). */
export function envPairs(t: FileTransport): string[] {
  return t.kind === "stdio" ? t.env.filter((r) => r.enabled).map((r) => `${r.name}=${r.value}`) : [];
}

/**
 * 실제로 쓸 작업 폴더(데몬 규칙과 같다): 적었으면 그 값, 비었으면 프로젝트 파일은 그 프로젝트 루트,
 * 초안·개인 파일은 없음(`null`, 실행하지 않음).
 */
export function effectiveCwd(t: FileTransport, project: { label: string } | null): string | null {
  if (t.kind !== "stdio") return null;
  if (t.cwd) return t.cwd;
  return project ? `프로젝트 루트(${project.label})` : null;
}

export interface McpItem {
  viewUri?: string;
  /** 도구·프롬프트 이름 또는 리소스 URI. */
  name: string;
  description: string;
}
export interface McpResult {
  viewUri?: string;
  id: string;
  label: string;
  json?: string;
  error?: string;
  cancelled?: boolean;
  uncertain?: boolean;
}
export type Pending = (
  | { kind: "list"; what: McpList; append?: boolean }
  | { kind: "call"; label: string; viewUri?: string; view?: string; toolName?: string }
) & {
  cancelling?: boolean;
};
export interface McpState {
  status: "connecting" | "ready" | "failed" | "closed";
  server: { name: string; version: string; protocol: string } | null;
  authorizeUrl: string | null;
  tools: McpItem[];
  resources: McpItem[];
  prompts: McpItem[];
  /** 목록마다 다음 쪽 커서(`nextCursor`). */
  next: Partial<Record<McpList, string>>;
  pending: Record<string, Pending>;
  /** 최근 것이 앞. */
  results: McpResult[];
  /** Earlier connections' interrupted calls. Do not carry payloads, login URLs or catalog selections across. */
  interrupted: string[];
  failure: { code: string; detail?: unknown; diagnosticId?: string } | null;
}

// At least the full set of in-flight requests must fit after a disconnect.
const MAX_RESULTS = 64;
const MAX_ITEMS = 1_000;

export function initialMcp(previous?: McpState | null): McpState {
  return {
    status: "connecting",
    server: null,
    authorizeUrl: null,
    tools: [],
    resources: [],
    prompts: [],
    next: {},
    pending: {},
    results: [],
    interrupted: previous
      ? [
          ...previous.results
            .filter((r) => r.uncertain)
            .map((r) => [previous.server?.name, r.id, r.label].filter(Boolean).join(" · ")),
          ...previous.interrupted,
        ].slice(0, MAX_RESULTS)
      : [],
    failure: null,
  };
}

function view(item: Record<string, unknown>) {
  const meta = item._meta;
  if (!isObject(meta)) return {};
  const legacy = meta["ui/resourceUri"];
  const modern = isObject(meta.ui) ? meta.ui.resourceUri : undefined;
  if (modern !== undefined && legacy !== undefined && modern !== legacy) return {};
  const uri = modern ?? legacy;
  return typeof uri === "string" && uri.length <= 2048 && /^ui:\/\/[^\s]+$/.test(uri) ? { viewUri: uri } : {};
}
function successful(json: string) {
  try {
    const result: unknown = JSON.parse(json);
    return (
      isObject(result) &&
      (result.isError === undefined || result.isError === false) &&
      Array.isArray(result.content) &&
      result.content.every(isObject)
    );
  } catch {
    return false;
  }
}

function items(json: string, what: McpList): { items: McpItem[]; next?: string } {
  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch {
    return { items: [] };
  }
  if (!isObject(value)) return { items: [] };
  const list = Array.isArray(value[what]) ? (value[what] as unknown[]) : [];
  const key = what === "resources" ? "uri" : "name";
  const out = list.flatMap((item) =>
    isObject(item) && typeof item[key] === "string"
      ? [
          {
            ...(what === "tools" ? view(item) : {}),
            name: item[key],
            description: typeof item.description === "string" ? item.description : "",
          },
        ]
      : [],
  );
  return { items: out, ...(typeof value.nextCursor === "string" ? { next: value.nextCursor } : {}) };
}

export function busy(state: McpState, pending: Pending) {
  const entries = Object.values(state.pending);
  return (
    entries.length >= MAX_RESULTS ||
    entries.some((p) =>
      p.kind === "list"
        ? pending.kind === "list" && pending.what === p.what
        : pending.kind === "call" && (pending.toolName ?? pending.label) === (p.toolName ?? p.label),
    )
  );
}

const pushResult = (state: McpState, result: McpResult) => ({
  ...state,
  results: [result, ...state.results].slice(0, MAX_RESULTS),
});

/**
 * Closing the local stream stops waiting. The remote server may already have executed the call.
 */
export function leaveMcp(state: McpState): McpState {
  if (state.status === "failed" || state.status === "closed") return state;
  const interrupted = Object.entries(state.pending).flatMap(([id, pending]) =>
    pending.kind === "call" ? [{ id, label: pending.label, uncertain: true }] : [],
  );
  return {
    ...state,
    status: "closed",
    authorizeUrl: null,
    pending: {},
    results: [...interrupted.reverse(), ...state.results].slice(0, MAX_RESULTS),
  };
}

// Record only the tool name and the immutable local IDs. The webview never
// sees an approval token again, and the pane never retains its arguments.
export function noteViewCall(state: McpState, input: McpInput): McpState | null {
  if (input.type === "cancel") {
    const pending = state.pending[input.id];
    return pending?.kind === "call" && pending.view ? applyMcp(state, { type: "cancelled", id: input.id }) : state;
  }
  if (input.type !== "view" || (input.action.type !== "approve" && input.action.type !== "prepare")) return state;
  const { name, view } = input.action;
  const call: Pending = { kind: "call", label: "MCP 앱 · " + name, toolName: name, view };
  if (state.status !== "ready" || busy(state, call) || state.pending[input.id]) return null;
  if (input.action.type === "prepare") return state;
  return { ...state, pending: { ...state.pending, [input.id]: call } };
}

export function applyMcp(state: McpState, event: McpEvent): McpState {
  if (state.status === "closed" || state.status === "failed") return state;
  switch (event.type) {
    case "view": {
      const pending = state.pending[event.id];
      if (pending?.kind !== "call" || !pending.view) return state;
      if (pending.view !== event.event.view || event.event.type !== "result")
        return applyMcp(state, { id: event.id, type: "cancelled" });
      return applyMcp(state, { id: event.id, type: "result", json: event.event.json });
    }
    case "authorize":
      return state.status === "connecting" ? { ...state, authorizeUrl: event.url } : state;
    case "ready":
      if (state.status !== "connecting") return state;
      return {
        ...state,
        status: "ready",
        authorizeUrl: null,
        server: { name: event.serverName, version: event.serverVersion, protocol: event.protocolVersion },
      };
    case "cancelled":
    case "error":
    case "result": {
      if (!Object.hasOwn(state.pending, event.id)) return state;
      const { [event.id]: pending, ...rest } = state.pending;
      if (!pending) return state;
      const next = { ...state, pending: rest };
      const label = pending.kind === "call" ? pending.label : `${pending.what} 목록`;
      if (event.type === "cancelled")
        return pushResult(next, { id: event.id, label, cancelled: true, uncertain: pending.kind === "call" });
      if (event.type === "error")
        return pushResult(next, {
          id: event.id,
          label,
          error: `${event.code} ${event.message}`,
          uncertain: pending.kind === "call" && event.code === -32001,
        });
      if (pending.kind === "list") {
        const page = items(event.json, pending.what);
        const { [pending.what]: _, ...cursors } = next.next;
        return {
          ...next,
          [pending.what]: [...(pending.append ? next[pending.what] : []), ...page.items].slice(0, MAX_ITEMS),
          next: page.next ? { ...cursors, [pending.what]: page.next } : cursors,
        };
      }
      return pushResult(next, {
        id: event.id,
        label,
        json: event.json,
        ...(pending.viewUri && successful(event.json) ? { viewUri: pending.viewUri } : {}),
      });
    }
    case "failed":
      return { ...leaveMcp(state), status: "failed", failure: { code: event.error.code, detail: event.error.detail } };
    case "closed":
      return leaveMcp(state);
  }
}
