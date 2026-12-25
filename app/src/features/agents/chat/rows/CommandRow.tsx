import type { ReactNode } from "react";
import type { ChatItemBody, TimelineItem } from "../../../../rpc/gen/rpc";
import s from "../Chat.module.css";
import { Fold, Status } from "./Fold";
import { Output, TextHead } from "./Output";
import { commandLine, firstLine } from "./summary";

export function CommandRow({
  item: { position, open },
  body: { command, folder, output, exitCode, status },
  workdir,
  awaits,
}: {
  item: TimelineItem;
  body: Extract<ChatItemBody, { kind: "command" }>;
  workdir: string;
  awaits: boolean;
}): ReactNode {
  return (
    <Fold
      keep={`${position}:command`}
      head={
        <>
          <span className={`${s.main} ${s.command}`}>$ {firstLine(commandLine(command))}</span>{" "}
          <Status status={status} exitCode={exitCode || undefined} awaits={awaits} />
        </>
      }
    >
      {() => (
        <>
          <TextHead label="명령" copy={command} />
          <div className={s.code}>{command}</div>
          {folder && folder !== workdir && <p className={s.note}>{folder}</p>}
          <Output output={output} growing={open} keep={`${position}:output`} label="출력" />
        </>
      )}
    </Fold>
  );
}
