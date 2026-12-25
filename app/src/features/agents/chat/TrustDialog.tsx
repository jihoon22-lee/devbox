import type { AgentsError, TrustChoice } from "../../../rpc/gen/rpc";
import { AskDialog } from "./AskDialog";
import s from "./Chat.module.css";
import type { AskedWorktree } from "./useAskFirst";

/** File names that are drawn; the rest is counted. */
const SHOWN = 50;

/** Whether the tool may use the settings files of this folder. Without files nobody knows which ones it reads. */
export function TrustDialog({
  detail,
  verb,
  worktree,
  round,
  busy,
  onAnswer,
  onCancel,
}: {
  detail: Extract<AgentsError, { code: "agents.folder_trust" }>["detail"];
  verb: string;
  worktree?: AskedWorktree;
  round: number;
  busy: boolean;
  onAnswer: (choice: TrustChoice) => void;
  onCancel: () => void;
}) {
  const files = detail.files.slice(0, SHOWN);
  const more = detail.more + detail.files.length - files.length;
  const known = files.length > 0;
  const without = { key: "without", label: `설정 없이 ${verb}`, press: () => onAnswer("without") };
  return (
    <AskDialog
      title={known ? "이 폴더의 도구 설정을 쓸까요?" : "이 폴더에서 이 도구를 쓸까요?"}
      yes={[
        ...(detail.without ? [without] : []),
        {
          key: "use",
          label: known ? `이 폴더의 설정을 쓰고 ${verb}` : `이 폴더에서 ${verb}`,
          variant: "primary",
          press: () => onAnswer("use"),
        },
      ]}
      round={round}
      busy={busy}
      onCancel={onCancel}
    >
      {/* Always the project's folder, also for a task that runs in a work folder. */}
      <p className={s.text}>{detail.folder}</p>
      {worktree?.workdir && <p className={s.text}>이 작업의 작업 폴더: {worktree.workdir}</p>}
      {known && (
        <ul className={s.text}>
          {files.map((file) => (
            <li key={file}>{file}</li>
          ))}
        </ul>
      )}
      {more > 0 && <p>외 {more}개</p>}
      {detail.note && <p className={s.text}>{detail.note}</p>}
      {known ? (
        <>
          <p>이 파일은 명령을 실행하거나, 묻지 않고 실행할 수 있는 명령을 늘릴 수 있습니다. 믿는 폴더일 때만 쓰세요.</p>
          <p>답은 이 폴더에 저장합니다. 파일의 내용이 바뀌어도 다시 묻지 않고, 새 설정 파일이 생기면 다시 묻습니다.</p>
        </>
      ) : (
        <p>답은 이 폴더에 저장하고 다시 묻지 않습니다. 도구 프로필의 acp를 바꾸면 다시 묻습니다.</p>
      )}
      {worktree && (
        <p>
          이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다.
          {known && " 다른 브랜치의 파일은 내용이 다를 수 있습니다."}
        </p>
      )}
    </AskDialog>
  );
}
