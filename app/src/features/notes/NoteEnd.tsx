import { messageText } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import s from "./notes.module.css";

const LINES = 20;
const CHARS = 4000;

function endOf(text: string): string {
  const tail = text
    .trimEnd()
    .slice(-CHARS)
    // The second half of a character that was cut.
    .replace(/^[\uDC00-\uDFFF]/, "");
  return tail
    .split(/\r\n?|\n/)
    .slice(-LINES)
    .join("\n");
}

/**
 * The last lines of the note at `path` as they are written, read from the daemon: whether a text whose
 * request was lost is there. Read anew when there is a connection again and after each `asking`.
 */
export function NoteEnd({ path, made, asking }: { path: string; made: boolean; asking: boolean }) {
  const online = useRpcSession().state === "ready";
  const { data, error, isFetching } = useRpcQuery("notes.read", { path }, { enabled: !asking, staleTime: 0 });
  const said = () => {
    if (!online) return "연결이 끊겨 노트의 끝을 아직 읽지 못했습니다.";
    if (asking || isFetching) return "읽는 중…";
    if (made && error?.code === "notes.not_found") return `‘${path}’ 노트가 아직 없습니다.`;
    if (error) return `노트의 끝을 읽지 못했습니다. ${messageText(error.code, error.detail, error.diagnosticId)}`;
    return data?.text.trim() ? undefined : "노트가 비어 있습니다.";
  };
  const instead = said();
  return (
    <section aria-label="노트의 끝" className={s.field}>
      {`‘${path}’의 끝`}
      {instead ? (
        <p className={s.problem}>{instead}</p>
      ) : (
        // It scrolls, and the keys reach only what has the focus.
        <pre tabIndex={0} className={s.end}>
          {endOf(data?.text ?? "")}
        </pre>
      )}
    </section>
  );
}
