import type { SaveConnection } from "../../rpc/gen/rpc";
import { shown } from "../agents/chat/unseen";

export type Config = SaveConnection["config"];
type Preview = { config: Config; error?: never } | { config?: never; error: string };
const bytes = (value: string) => new TextEncoder().encode(value).length;

// Mirror the daemon's address policy for immediate feedback. The daemon still validates
// both destinations and checks for secret literals independently before saving.
function address(value: string) {
  if (
    !/^https?:\/\/[^/]/i.test(value) ||
    bytes(value) > 2048 ||
    /[\s\\?#@]|%(?:2e|2f|5c|0a|0d|00)/i.test(value) ||
    shown(value) !== value ||
    value.split("/").some((part) => part === "." || part === "..")
  ) {
    return null;
  }
  try {
    const url = new URL(value);
    const local = /^(localhost|\[::1\]|127(?:\.\d+){3})$/.test(url.hostname);
    if (url.port === "0" || (url.protocol !== "https:" && !local) || bytes(url.href) > 2048) return null;
    return url;
  } catch {
    return null;
  }
}

export function previewOf(draft: Config): Preview {
  const name = draft.name.trim();
  if (!name || bytes(name) > 160 || shown(name) !== name) {
    return { error: "연결 이름을 제어 문자 없이 160바이트 이내로 입력하세요." };
  }
  const endpoint = address(draft.endpoint);
  if (!endpoint) return { error: "요청 URL의 형식과 주소를 확인하세요." };
  let cardUrl = null;
  if (draft.protocol === "a2a") {
    const card = draft.cardUrl ? address(draft.cardUrl) : new URL("/.well-known/agent-card.json", endpoint);
    if (!card || card.origin !== endpoint.origin || bytes(card.href) > 2048) {
      return { error: "에이전트 카드 URL은 요청 URL과 전송 방식, 호스트, 포트가 같아야 합니다." };
    }
    cardUrl = card.href;
  }
  return { config: { ...draft, name, endpoint: endpoint.href, cardUrl } };
}
