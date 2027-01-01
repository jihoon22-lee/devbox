import type { McpViewEvent } from "../../../../../rpc/gen/rpc";

declare const __APP_VERSION__: string;
export type Opened = Extract<McpViewEvent, { type: "opened" }>;
export type RequestId = string | number;
export type Fields = Record<string, unknown>;
export interface Source {
  resultId: string;
  uri: string;
  tool: string;
}
export type Prompt = { kind: "tool"; name: string; argumentsJson: string } | { kind: "message"; text: string };
export const PROTOCOL = "2026-01-26";
export const ready = "ui/notifications/sandbox-proxy-ready";
export const notify = (method: string, params: Fields = {}) => ({ jsonrpc: "2.0", method, params });
export const ok = (id: RequestId, result: Fields = {}) => ({ jsonrpc: "2.0", id, result });
export const error = (id: RequestId, code: number, message: string) => ({
  jsonrpc: "2.0",
  id,
  error: { code, message },
});
export const bytes = (text: string) => new TextEncoder().encode(text).length;
export const fields = (raw: unknown): raw is Fields => typeof raw === "object" && raw !== null && !Array.isArray(raw);
export const isId = (id: unknown): id is RequestId =>
  (typeof id === "string" && !!id && bytes(id) <= 128 && !/[\p{C}]/u.test(id)) ||
  (typeof id === "number" && Number.isSafeInteger(id));
export function resource(uri: unknown): uri is string {
  return typeof uri === "string" && /^ui:\/\/[^\s]+$/u.test(uri) && !/[\p{C}\\]/u.test(uri) && bytes(uri) <= 2048;
}
// Tool results can contain 64-bit identifiers. Keep the original JSON available
// instead of forwarding or pretty-printing a different identifier.
export function parseDisplayJson(raw: string): unknown {
  return JSON.parse(raw, (_key, value: unknown) => {
    if (
      typeof value === "number" &&
      (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))
    ) {
      throw new Error("view_number");
    }
    return value;
  });
}
export function parseObject(raw: string, limit = 262144) {
  if (bytes(raw) > limit) throw new Error("view_too_large");
  const value = parseDisplayJson(raw);
  if (!fields(value)) throw new Error("view_protocol");
  return value;
}
export function supported(p: Fields) {
  if (p.protocolVersion !== PROTOCOL || !fields(p.appInfo) || !fields(p.appCapabilities)) return false;
  const { name, version } = p.appInfo;
  const modes = p.appCapabilities.availableDisplayModes;
  return (
    typeof name === "string" &&
    name.length > 0 &&
    name.length <= 256 &&
    typeof version === "string" &&
    version.length <= 80 &&
    (modes === undefined || (Array.isArray(modes) && modes.includes("inline")))
  );
}
export function initialized() {
  return {
    protocolVersion: PROTOCOL,
    hostInfo: { name: "Devbox", version: __APP_VERSION__ },
    hostCapabilities: {
      serverTools: {},
      serverResources: {},
      sandbox: {
        permissions: {},
        csp: { connectDomains: [], resourceDomains: [], frameDomains: [], baseUriDomains: [] },
      },
    },
    hostContext: {
      displayMode: "inline",
      availableDisplayModes: ["inline"],
      platform: "desktop",
      locale: "ko-KR",
      theme: document.documentElement.dataset.theme === "light" ? "light" : "dark",
      containerDimensions: { maxHeight: 900, maxWidth: 1240 },
    },
  };
}
export function message(p: Fields) {
  if (p.role !== "user") return;
  const content = Array.isArray(p.content) ? p.content : [p.content];
  if (!content.length || content.length > 32) return;
  const parts: string[] = [];
  for (const item of content) {
    if (!fields(item) || item.type !== "text" || typeof item.text !== "string") return;
    parts.push(item.text);
  }
  const text = parts.join("\n");
  return text.trim() && bytes(text) <= 60 * 1024 ? text : undefined;
}
export function tool(p: Fields) {
  const name = p.name;
  const args = p.arguments === undefined ? {} : p.arguments;
  if (!fields(args) || typeof name !== "string" || !name || /[\p{C}]/u.test(name) || bytes(name) > 256) return;
  const argumentsJson = JSON.stringify(args);
  if (bytes(argumentsJson) > 128 * 1024) return;
  return { name, argumentsJson };
}
export function size(p: Fields, last: { width: number; height: number }) {
  const bounded = (value: unknown, previous: number, low: number, high: number) =>
    typeof value === "number" && Number.isFinite(value) && value > 0
      ? Math.max(low, Math.min(high, Math.ceil(value)))
      : previous;
  return { width: bounded(p.width, last.width, 360, 1240), height: bounded(p.height, last.height, 220, 900) };
}

const reasons: Record<string, string> = {
  view_permissions: "이 앱에는 허용하지 않은 권한이나 외부 연결이 필요합니다.",
  view_resource: "앱 리소스의 주소, 형식 또는 내용이 맞지 않습니다.",
  view_sensitive: "비밀 값을 가려야 하는 화면이나 요청은 열 수 없습니다.",
  view_too_large: "앱 화면이나 메시지가 허용 크기를 넘었습니다.",
  view_stale: "연결이나 원래 도구 결과가 바뀌었습니다. 목록을 끝까지 읽고 결과를 확인하세요.",
  tool_list_changed: "서버의 도구 목록이 바뀌었습니다. 새 목록에서 다시 확인하세요.",
  view_tool: "앱에 공개되지 않았거나 지원하지 않는 도구입니다.",
  view_busy: "이 연결에서 처리 중인 요청이 있습니다. 완료한 뒤 다시 시도하세요.",
  view_number: "정확하게 표시할 수 없는 숫자가 있습니다. 원래 JSON 결과를 확인하세요.",
  view_approval: "도구나 인자가 변경되어 승인이 무효입니다.",
  view_session: "MCP 연결이 종료됐습니다.",
  view_unavailable: "격리된 화면을 열거나 유지할 수 없습니다. WebView2 버전과 브라우저 설정을 확인하세요.",
  cancelled: "요청 대기를 중단했습니다.",
};
export function failure(value: unknown) {
  return (
    (value instanceof Error && Object.hasOwn(reasons, value.message) ? reasons[value.message] : undefined) ??
    "격리된 화면을 열거나 유지할 수 없습니다. 원래 JSON 결과를 확인하세요."
  );
}
