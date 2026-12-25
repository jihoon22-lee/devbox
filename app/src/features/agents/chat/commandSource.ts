import type { ChatCommand } from "../../../rpc/gen/rpc";
import type { SuggestSource } from "./suggest";

/** How well a command fits, the best first. `query` is in lower case. */
function rank({ name, description }: ChatCommand, query: string): number {
  const low = name.toLowerCase();
  // Otherwise a pick would make a longer one of a name that is written in full.
  if (low === query) return 0;
  if (low.startsWith(query)) return 1;
  // `first` finds `skill:first-skill`.
  if ([...low.matchAll(/[:\-_]/g)].some(({ index }) => low.startsWith(query, index + 1))) return 2;
  if (low.includes(query)) return 3;
  return description.toLowerCase().includes(query) ? 4 : 5;
}

/** The commands a tool told of, for a first word that starts with `/`. `null`: it has not told yet. */
export function commandSource(commands: readonly ChatCommand[] | null): SuggestSource {
  return {
    id: "command",
    at({ before, after, first }) {
      const word = first ? /^\/(\S*)$/.exec(before) : null;
      if (!word) return undefined;
      return { from: 0, to: before.length + /^\S*/.exec(after)![0].length, query: word[1]! };
    },
    find(query) {
      if (!commands) return { items: [], note: "도구가 아직 명령 목록을 알려 주지 않았습니다." };
      if (!commands.length) return { items: [], note: "이 도구가 알려 준 명령이 없습니다." };
      const low = query.toLowerCase();
      const items = commands
        .map((command) => ({ command, rank: rank(command, low) }))
        .filter((each) => each.rank < 5)
        .sort((a, b) => a.rank - b.rank)
        .map(({ command: { name, description } }) => ({
          label: `/${name}`,
          detail: description,
          insert: `/${name} `,
          command: name,
        }));
      return items.length ? { items } : { items, note: "맞는 명령이 없습니다." };
    },
  };
}
