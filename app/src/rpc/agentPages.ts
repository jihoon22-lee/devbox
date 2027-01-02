import { type RpcClient, RpcError } from "./client";
import type { Methods } from "./gen/rpc";

type Page<T> = { rev: string; items: T[]; inbox?: import("./gen/rpc").AttentionItem[]; nextAfterId?: string | null };

/** A second page at another revision cannot be joined to the first. */
async function allPages<T>(read: (afterId?: string) => Promise<Page<T>>) {
  for (let attempt = 0; attempt <= 2; attempt++) {
    const first = await read();
    const items = [...first.items];
    const inbox = first.inbox && [...first.inbox];
    const cursors = new Set<string>();
    let page = first;
    let drift = false;
    while (page.nextAfterId) {
      if (cursors.has(page.nextAfterId)) throw new RpcError("agents.list_changed");
      cursors.add(page.nextAfterId);
      page = await read(page.nextAfterId);
      if (page.rev !== first.rev) {
        drift = true;
        break;
      }
      items.push(...page.items);
      inbox?.push(...(page.inbox ?? []));
    }
    if (!drift) return { rev: first.rev, items, ...(inbox ? { inbox } : {}) };
  }
  throw new RpcError("agents.list_changed");
}

export async function readAgentList(client: RpcClient, params: Methods["agents.list"]["params"], signal: AbortSignal) {
  return allPages((afterId) => client.call("agents.list", afterId ? { ...params, afterId } : params, { signal }));
}
export async function readAttention(
  client: RpcClient,
  params: Methods["agents.attention"]["params"],
  signal: AbortSignal,
) {
  const result = await allPages((afterId) =>
    client.call("agents.attention", afterId ? { ...params, afterId } : params, { signal }),
  );
  return { ...result, nextAfterId: null };
}
