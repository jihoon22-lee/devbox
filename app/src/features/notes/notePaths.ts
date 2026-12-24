import type { DocKey } from "../../rpc/gen/rpc";
import type { TargetOf } from "../../workbench/target";

/** The documents root of the notes vault (`crates/notes` `VAULT`). */
export const VAULT = "vault";
export const noteKey = (path: string): DocKey => ({ root: VAULT, path });
export const fileName = (path: string) => path.split("/").pop() ?? path;
export const stem = (path: string) => fileName(path).replace(/\.md$/i, "");
export const folderOf = (path: string) => path.split("/").slice(0, -1).join("/");
export const joinPath = (folder: string, name: string) => (folder ? `${folder}/${name}` : name);
export const noteTarget = (path: string): TargetOf<"document"> => ({ kind: "document", root: VAULT, path });

const MAX_TITLE_BYTES = 256;

/** Why the daemon would refuse `title` (`notes.create` trims it first); shown under the field. */
export function titleProblem(title: string): string | undefined {
  const trimmed = title.trim();
  if (!trimmed) return "제목을 입력해 주세요.";
  if (new TextEncoder().encode(trimmed).length > MAX_TITLE_BYTES) return "제목이 너무 깁니다. 더 짧게 입력해 주세요.";
  return /\p{Cc}/u.test(trimmed) ? "제목에 쓸 수 없는 제어 글자가 있습니다." : undefined;
}
