/** The files and folders of the work folder, for a word that starts with `@`. Only their paths are written. */
import { RpcError } from "../../../rpc/client";
import type { FolderHit } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import type { FolderSearch } from "./folderSearch";
import type { Suggestion, SuggestSource } from "./suggest";
import { copied } from "./taskFiles";

/** At the start of a line, or behind a space or an opening bracket. Behind `@"` a space is part of the word. */
const WORD = /(?<=^|[\s([{])@(?:"[^"]*|[^\s"]*)$/;
/** Up to the closing stroke. One behind a space opens the next word: without its own, a word ends at a space. */
const QUOTED_REST = /^(?:[^"]*[^"\s(])?"/;

/** What is written for a file or folder. `undefined`: a name that cannot be written in a text. */
export function writtenPath({ path, kind }: FolderHit): string | undefined {
  if (/["\p{Cc}]/u.test(path)) return undefined;
  const written = kind === "directory" ? `${path}/` : path;
  return /\s/.test(written) ? `@"${written}" ` : `@${written} `;
}

function candidate(hit: FolderHit): Suggestion[] {
  const insert = writtenPath(hit);
  if (insert === undefined) return [];
  const cut = hit.path.lastIndexOf("/");
  // Names are text of others: a character that is not seen is written out, but goes in as it is.
  const label = copied(hit.path.slice(cut + 1)) + (hit.kind === "directory" ? "/" : "");
  return [{ label, detail: cut < 0 ? undefined : copied(hit.path.slice(0, cut)), insert }];
}

const PAIRS: Record<string, string> = { ")": "(", "]": "[", "}": "{" };
/**
 * How much of `rest` belongs to the unquoted word that began with `head`: not a closing bracket that was not
 * opened in it, nor `,` `;` `:` at its end.
 */
function wordRest(head: string, rest: string): string {
  const open: string[] = [];
  let length = 0;
  for (const [at, char] of [...`${head}${rest}`].entries()) {
    if ("([{".includes(char)) open.push(char);
    else if (PAIRS[char]) {
      if (open.at(-1) === PAIRS[char]) open.pop();
      else if (at >= [...head].length) break;
    }
    if (at >= [...head].length) length += char.length;
  }
  return rest.slice(0, length).replace(/[,;:]+$/, "");
}

export function pathSource(search: FolderSearch): SuggestSource {
  return {
    id: "path",
    at({ before, after }) {
      const word = WORD.exec(before);
      if (!word) return undefined;
      const quoted = word[0][1] === '"';
      const rest = (quoted && QUOTED_REST.exec(after)?.[0]) || wordRest(word[0].slice(1), /^[^\s"]*/.exec(after)![0]);
      return { from: word.index, to: before.length + rest.length, query: word[0].slice(quoted ? 2 : 1) };
    },
    async find(query) {
      try {
        const hits = await search.find(query);
        if (!hits) return undefined;
        const items = hits.items.flatMap(candidate);
        if (hits.truncated) {
          const note = items.length
            ? "파일이 많아 일부만 찾음"
            : "파일이 많아 일부만 찾았습니다. 맞는 파일이 없습니다.";
          return { items, note };
        }
        return items.length ? { items } : { items, note: "맞는 파일이 없습니다." };
      } catch (error) {
        const { code, detail, diagnosticId } = error instanceof RpcError ? error : new RpcError("internal");
        return { items: [], note: messageText(code, detail, diagnosticId) };
      }
    },
  };
}
