import { useParams } from "@tanstack/react-router";
import { useState } from "react";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useStartSource } from "../../shell/startSource";
import { EmptyState } from "../../ui";
import { TerminalView } from "./deferredTerminal";
import s from "./TerminalPage.module.css";
import { usePopoutTitle } from "./usePopoutTitle";
export function PopoutTerminal() {
  const { id } = useParams({ strict: false }) as { id?: string };
  const [ended, setEnded] = useState(false);
  const sessions = useRpcQuery("terminal.list", { projectId: null }, { enabled: !!id && !ended });
  useTopicInvalidation("terminal.changed", [["terminal.list", { projectId: null }]]);
  const title = sessions.data?.items.find((session) => session.id === id)?.title ?? "터미널";
  usePopoutTitle(title);
  useStartSource("page", id && !ended ? { kind: "terminal", id } : undefined);
  return (
    <div className={s.popout}>
      {id && !ended ? (
        <TerminalView id={id} autoFocus onClose={() => setEnded(true)} />
      ) : (
        <EmptyState title="터미널이 끝났습니다" />
      )}
    </div>
  );
}
