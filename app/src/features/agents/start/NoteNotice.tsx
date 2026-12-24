import { Button } from "../../../ui";
import type { StartDraft } from "./startDraft";

/** 을 or 를 behind `word`, or both when it does not end in a Korean syllable. */
function particle(word: string): string {
  const syllable = word.normalize("NFC").charCodeAt(word.normalize("NFC").length - 1) - 0xac00;
  if (!(syllable >= 0 && syllable < 11172)) return "을(를)";
  return syllable % 28 ? "을" : "를";
}

/** Which part of a note the instruction holds. Nothing when it is what the user selected, whole. */
export function NoteNotice({ draft, onShowEnd }: { draft: StartDraft; onShowEnd(): void }) {
  const { note, truncated } = draft;
  // A draft of an older app knows only that something is missing.
  if (!note) return truncated ? <p role="status">노트 내용이 길어 처음 64 KiB만 지시문에 넣었습니다.</p> : null;
  const { title, whole, cut } = note;
  if (!cut) return whole ? <p role="status">{`고른 글이 없어 ‘${title}’ 전체를 넣었습니다.`}</p> : null;
  const [line, lines] = [cut.line, cut.lines].map((count) => count.toLocaleString("ko-KR"));
  const what = whole
    ? `고른 글이 없어 ‘${title}’${particle(title)} 처음부터 넣었습니다.`
    : "고른 글이 길어 다 넣지 못했습니다.";
  return (
    <p>
      <span role="status">{`${what} 지시문은 64 KiB까지라 ${lines}줄 가운데 ${line}번째 줄에서 끝납니다.`}</span>{" "}
      <Button size="sm" onClick={onShowEnd}>
        끝난 곳 보기
      </Button>
    </p>
  );
}
