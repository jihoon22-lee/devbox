import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { DocKey } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Banner, Button, ConfirmDialog, Dialog } from "../../ui";
import { startedHere } from "../../workbench/input";
import { findPane } from "../../workbench/layout";
import { closeTargets } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { documentTarget, targetKey } from "../../workbench/target";
import { useDocuments } from "../documents/store";
import { validCodeKey } from "./editor/location";
import { openFile } from "./openFile";
import { forgetPosition } from "./positions";
import { invalidateProjectTrees, projectIdFromRoot } from "./session";
import s from "./source.module.css";
export type FileOperation = { kind: "create" | "rename" | "delete"; key: DocKey };
export function FileOperationDialog({ operation, onClose }: { operation: FileOperation; onClose(): void }) {
  return operation.kind === "delete" ? (
    <DeleteDialog docKey={operation.key} onClose={onClose} />
  ) : (
    <NameDialog operation={operation} onClose={onClose} />
  );
}
function DeleteDialog({ docKey, onClose }: { docKey: DocKey; onClose(): void }) {
  const query = useRpcQuery("files.stat", { key: docKey }, { refetchOnWindowFocus: false });
  const remove = useRpcMutation("files.delete");
  const error = query.error ?? remove.error;
  const cache = useQueryClient();
  return (
    <ConfirmDialog
      open
      title="파일 삭제"
      body={`${docKey.path}을(를) 삭제합니다. 휴지통으로 옮기지 않습니다. 폴더는 비어 있어야 합니다.`}
      confirmLabel="삭제"
      tone="danger"
      disabled={!query.data || query.isFetching || remove.isPending || remove.isError}
      onCancel={() => !remove.isPending && onClose()}
      onConfirm={() => {
        if (!query.data) return;
        remove.mutate(
          { key: query.data.key, expect: query.data.rev },
          {
            onSuccess: () => {
              forget(docKey);
              void invalidateProjectTrees(cache, [projectIdFromRoot(docKey.root)]);
              onClose();
            },
          },
        );
      }}
    >
      {query.data && <p>확인한 크기: {query.data.rev.size.toLocaleString("ko")} 바이트</p>}
      {error && (
        <Banner tone="danger">
          {messageText(error.code, error.detail, error.diagnosticId)}
          <Button
            onClick={() => {
              remove.reset();
              void query.refetch();
            }}
          >
            새 상태 확인
          </Button>
        </Banner>
      )}
    </ConfirmDialog>
  );
}
/** A restored pane nobody has looked at has no document that would show its file as deleted. */
function forget(key: DocKey) {
  // An open document keeps its pane, where its text can still be read.
  if (useDocuments.getState().find(key)) return;
  const pane = targetKey(documentTarget(key));
  if (findPane(useWorkbench.getState().layout, pane)) void closeTargets([pane]);
  forgetPosition(key);
}
function NameDialog({ operation, onClose }: { operation: FileOperation; onClose(): void }) {
  const [name, setName] = useState(operation.key.path);
  const [busy, setBusy] = useState(false);
  const create = useRpcMutation("files.create");
  const rename = useRpcMutation("documents.rename");
  const cache = useQueryClient();
  const key = { root: operation.key.root, path: name };
  const valid = validCodeKey(key);
  const error = create.error ?? rename.error;
  const submit = async () => {
    if (!valid || busy) return;
    setBusy(true);
    try {
      const projectId = projectIdFromRoot(operation.key.root);
      if (operation.kind === "create") {
        // An answer that comes after the user went elsewhere opens behind.
        const here = startedHere();
        const file = await create.mutateAsync({ key });
        // Closed first: the pane cannot take the focus from under a dialog.
        onClose();
        openFile(file.key, { show: here() ? "focus" : "behind" });
      } else {
        const doc = useDocuments.getState().find(operation.key);
        await rename.mutateAsync({ key: operation.key, to: key, leaseId: doc?.leaseId ?? null });
        onClose();
      }
      void invalidateProjectTrees(cache, [projectId]);
    } catch {
      /* The mutation retains its typed error and idempotent retry identity. */
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      title={operation.kind === "create" ? "새 파일" : "이름 바꾸기"}
      description="프로젝트 안의 상대 경로를 입력하세요."
      onOpenChange={(open) => !open && !busy && onClose()}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            취소
          </Button>
          <Button variant="primary" disabled={busy || !valid} onClick={() => void submit()}>
            {operation.kind === "create" ? "만들기" : "이름 바꾸기"}
          </Button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <label className={s.field}>
          파일 경로
          <input aria-label="파일 경로" value={name} onChange={(e) => setName(e.currentTarget.value)} disabled={busy} />
        </label>
      </form>
      {error && <Banner tone="danger">{messageText(error.code, error.detail, error.diagnosticId)}</Banner>}
    </Dialog>
  );
}
