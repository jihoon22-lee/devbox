import { createStore } from "zustand";
import type { RpcClient } from "../../../rpc/client";
import type { ContextSource } from "../../../rpc/gen/rpc";
import { useToasts } from "../../../ui";
import { wasDeleted } from "../history/deleted";
import { bytes, validSource } from "./model";

export type Entry = { key: string; source: ContextSource };
export type Opening = { task?: string; projectId?: string; selected?: string };
type State = { items: Entry[]; open?: Opening };
function empty() {
  return createStore<State>(() => ({ items: [] }));
}
const sessions = new WeakMap<RpcClient, ReturnType<typeof empty>>();
export function shelf(client: RpcClient) {
  let current = sessions.get(client);
  if (!current) {
    current = empty();
    sessions.set(client, current);
  }
  return current;
}

export function forgetSources(client: RpcClient, ids: Set<string>) {
  const store = sessions.get(client);
  if (!store) return;
  const { items, open } = store.getState();
  store.setState({
    items: items.filter(({ source }) => !source.task || !ids.has(source.task)),
    open: open?.task && ids.has(open.task) ? undefined : open,
  });
}
export function materialTaskIds(client: RpcClient) {
  return (
    sessions
      .get(client)
      ?.getState()
      .items.flatMap(({ source }) => (source.task ? [source.task] : [])) ?? []
  );
}
export function showContext(client: RpcClient, open: Opening = {}) {
  if (client.state !== "ready" || (open.task && wasDeleted(open.task))) return;
  const store = shelf(client);
  if (!store.getState().open) store.setState({ open });
}

export async function collect(client: RpcClient, read: () => Promise<ContextSource>, openAfter = false) {
  const connection = client.welcomeCount;
  try {
    const source = await read();
    if (client.state !== "ready" || client.welcomeCount !== connection || (source.task && wasDeleted(source.task)))
      throw new Error("source changed");
    if (!validSource(source)) throw new Error("source range");
    const store = shelf(client);
    const { items } = store.getState();
    if (items.length >= 20 || items.reduce((n, i) => n + bytes(i.source.excerpt), bytes(source.excerpt)) > 256 * 1024) {
      useToasts.getState().push({
        tone: "warn",
        title: "이 창에 담을 수 있는 자료의 한도를 넘었습니다.",
        body: "자료를 20개, 합계 256 KiB 이내로 줄이세요.",
        action: { label: "자료 보기", run: () => showContext(client) },
      });
      return false;
    }
    const key = crypto.randomUUID();
    store.setState({ items: [...items, { key, source }] });
    if (openAfter) {
      showContext(client, { task: source.task, projectId: source.projectId, selected: key });
      return true;
    }
    useToasts.getState().push({
      tone: "ok",
      title: "선택한 내용을 이 창의 참고 자료에 담았습니다.",
      action: {
        label: "자료 보기",
        run: () => showContext(client, { task: source.task, projectId: source.projectId, selected: key }),
      },
    });
    return true;
  } catch {
    useToasts.getState().push({
      tone: "warn",
      title: "참고 자료에 담지 못했습니다.",
      body: "출처와 선택 범위, 비밀 저장소 잠금을 확인하세요. 자료 하나는 최대 64 KiB입니다.",
    });
    return false;
  }
}
