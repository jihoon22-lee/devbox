import { useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { Cell, Field, Row } from "../../../rpc/gen/rpc";
import { Button, ConfirmDialog, Dialog } from "../../../ui";
import { useDocuments } from "../../documents/store";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { noteKey } from "../notePaths";
import { requestPlace } from "../notePlace";
import { useNoteViews } from "../noteViews";
import { valueName } from "./rowChanges";
import { cellReason, rowReason } from "./texts";

interface Props {
  client: RpcClient;
  row: Row;
  field?: Field;
  cell?: Cell;
  offline: boolean;
  onClose(): void;
  onOpen(path: string): void;
  onEdit(empty: boolean): void;
  onFix(value: string): void;
  onNewId(): void;
}

async function openSource({ client, row, field, cell, onOpen }: Props) {
  const { path, problem } = row;
  const key = noteKey(path);
  const text =
    useDocuments.getState().find(key)?.text ??
    (await client.call("documents.read", { key }).catch(() => null))?.text ??
    "";
  const lines = text.split("\n");
  const property = problem ? "devbox-row" : field?.key;
  const index =
    problem?.kind === "twice"
      ? problem.second - 1
      : cell?.issue?.kind === "unread"
        ? cell.issue.line - 1
        : lines.findIndex(
            (line) =>
              line
                .split(":", 1)[0]
                ?.trim()
                .replace(/^['"]|['"]$/g, "") === property,
          );
  const at = lines.slice(0, Math.max(0, index)).reduce((n, line) => n + line.length + 1, 0);
  useNoteViews.getState().choose(path, "source");
  requestPlace(path, { at });
  onOpen(path);
}

export function IssueMenu(props: Props) {
  const { row, field, cell, onClose, offline } = props;
  const [confirm, ask] = useState(false);
  const [chooseCheck, showChecks] = useState(false);
  const { problem } = row;
  const issue = cell?.issue;
  const raw = issue?.kind === "unread" ? issue.raw : cell?.value;
  const reason = problem ? rowReason(problem, row.path) : issue && field ? cellReason(issue, field.type) : "";
  const suggestion = issue?.kind === "unknown" ? issue.suggest : null;
  const editable = !problem && field && issue?.kind !== "unread" && issue?.kind !== "long";
  if (confirm)
    return (
      <ConfirmDialog
        open
        title="새 행으로 만들기"
        body="이 노트에 새 행 ID를 붙입니다. 다른 노트는 그대로입니다."
        confirmLabel="새 행으로 만들기"
        tone="primary"
        onConfirm={() => {
          if (!offline) props.onNewId();
        }}
        onCancel={onClose}
      />
    );
  return (
    <Dialog
      open
      title="확인 필요"
      description={reason}
      width={380}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <div style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>
        {visible(Array.isArray(raw) ? raw.join(", ") : (raw ?? row.id ?? row.title))}
      </div>
      {editable && (
        <>
          {suggestion && (
            <Button
              aria-disabled={offline}
              onClick={() => {
                if (!offline) props.onFix(suggestion);
              }}
            >
              ‘{valueName(field, suggestion)}’으로 고치기
            </Button>
          )}
          {field.type === "multi" && (
            <Button
              aria-disabled={offline}
              onClick={() => {
                if (!offline) props.onEdit(false);
              }}
            >
              선택지 고치기
            </Button>
          )}
          {chooseCheck ? (
            <>
              <Button
                aria-disabled={offline}
                onClick={() => {
                  if (!offline) props.onFix("true");
                }}
              >
                체크
              </Button>
              <Button
                aria-disabled={offline}
                onClick={() => {
                  if (!offline) props.onFix("false");
                }}
              >
                체크 해제
              </Button>
            </>
          ) : (
            <Button
              aria-disabled={offline}
              onClick={() => {
                if (offline) return;
                if (field.type === "checkbox") showChecks(true);
                else props.onEdit(true);
              }}
            >
              다른 값으로 고치기
            </Button>
          )}
        </>
      )}
      {problem?.kind === "same_id" && (
        <Button
          aria-disabled={offline}
          onClick={() => {
            if (!offline) ask(true);
          }}
        >
          새 행으로 만들기
        </Button>
      )}
      <Button
        onClick={() => {
          onClose();
          void openSource(props);
        }}
      >
        원문에서 열기
      </Button>
    </Dialog>
  );
}
