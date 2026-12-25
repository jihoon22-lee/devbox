import s from "./Chat.module.css";
import { UNSEEN_CLASS } from "./unseen";

const unseen = new RegExp(`[${UNSEEN_CLASS}]`, "gu");

/** The normalized command, one quoted word per line. Escape literal backslashes before invisible characters. */
export function AcpCommand({ words }: { words: string[] }) {
  const quoted = words.map((word) =>
    JSON.stringify(word).replace(unseen, (char) => `\\u{${char.codePointAt(0)?.toString(16)}}`),
  );
  return (
    <div>
      <p>이 대화의 명령</p>
      <pre className={s.text} dir="ltr">
        {quoted.join("\n")}
      </pre>
    </div>
  );
}
