import type { AgentsError, TrustChoice } from "../../../rpc/gen/rpc";
import { AcpCommand } from "./AcpCommand";
import { AskDialog } from "./AskDialog";
import s from "./Chat.module.css";
import { numbered, shown } from "./unseen";
import type { AskedWorktree } from "./useAskFirst";

/** File names that are drawn; the rest is counted. */
const SHOWN = 50;

/** The verb where the user asks to be asked again: the tool is open. */
export const AGAIN = "다시 열기";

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
  const place = { directory: "폴더", managed: "독립 폴더", project: "프로젝트 폴더", worktree: "작업 폴더" }[
    detail.location
  ];
  const inWorktree = detail.location ? detail.location === "worktree" : !!worktree;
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
      {detail.tool && (
        <p className={s.text}>
          {shown(detail.tool)} · {place}
        </p>
      )}
      <p className={s.text}>{numbered(detail.folder)}</p>
      {inWorktree && worktree?.workdir && <p className={s.text}>이 작업의 작업 폴더: {numbered(worktree.workdir)}</p>}
      {known && (
        <ul className={s.text}>
          {files.map((file) => (
            <li key={file}>{numbered(file)}</li>
          ))}
        </ul>
      )}
      {more > 0 && <p>외 {more}개</p>}
      {detail.acp && <AcpCommand words={detail.acp} />}
      {detail.note && <p className={s.text}>{shown(detail.note)}</p>}
      {known ? (
        <>
          <p>이 파일은 명령을 실행하거나, 묻지 않고 실행할 수 있는 명령을 늘릴 수 있습니다. 믿는 폴더일 때만 쓰세요.</p>
          <p>답은 이 폴더에 저장합니다. 파일의 내용이 바뀌어도 다시 묻지 않고, 새 설정 파일이 생기면 다시 묻습니다.</p>
        </>
      ) : (
        <p>
          답은 이 폴더에 저장하고 다시 묻지 않습니다. 대화의 폴더 줄에서 [바꾸기]를 누르면 저장한 답을 지우고 다시
          묻습니다. 도구 프로필의 acp를 바꿔도 다시 묻습니다.
        </p>
      )}
      {!known && verb === AGAIN && (
        <>
          <p>저장한 답은 지웠습니다. [취소]를 누르면 지금 도구는 그대로이고, 다음에 열 때 다시 묻습니다.</p>
          <p>
            다시 열면 지금 도구를 끝냅니다. 도구에 지난 대화를 다시 여는 기능이 없으면 이 대화를 이어 갈 수 없습니다.
          </p>
        </>
      )}
      {(inWorktree || detail.worktree) && (
        <p>
          이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다.
          {known && " 다른 브랜치의 파일은 내용이 다를 수 있습니다."}
        </p>
      )}
    </AskDialog>
  );
}
