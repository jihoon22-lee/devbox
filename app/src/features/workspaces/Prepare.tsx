import { useEffect, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { WorkspaceAction, WorkspaceStatus } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { visibleTrustText as show, visibleTrustNote } from "../projects/visibleTrustText";
import { eligible, modeLabel, type Row, rows } from "./model";
import s from "./Workspace.module.css";

type Preview = {
  row: Row;
  directories: string[];
  copy: string[];
  setup: string[];
  masked: boolean;
  approved: boolean;
};
class PreviewError extends Error {}

async function preview(client: RpcClient, row: Row, signal: AbortSignal): Promise<Preview> {
  const { member, check } = row;
  if (!check || !eligible(member, check)) throw new PreviewError("대상이 달라졌습니다. 다시 확인하세요.");
  const p = await client.call(
    "projects.trust_preview",
    {
      id: member.projectId,
      operation: "create",
      worktree: true,
      agentId: null,
      worktrees: [],
    },
    { signal },
  );
  if (
    p.projectId !== member.projectId ||
    p.canonicalPath !== check.path ||
    !p.executionDirectories.length ||
    !p.digest ||
    !p.config ||
    p.status === "approval_required" ||
    p.requiresApproval ||
    (p.status === "approved" && !p.approved)
  ) {
    throw new PreviewError("프로젝트 실행 승인을 확인하지 못했습니다. 경로와 명령 설정을 다시 확인하세요.");
  }
  if (p.digest !== check.configDigest)
    throw new PreviewError("명령이나 복사 설정이 바뀌었습니다. 공간을 다시 확인하세요.");
  const { setup, copy } = p.config.agent;
  if (setup.length !== check.setupCount || copy.length !== check.copyCount)
    throw new PreviewError("준비할 내용이 바뀌었습니다. 다시 확인하세요.");
  let masked = false;
  const review = async (lines: string[]) => {
    const result: string[] = [];
    for (const text of lines) {
      const safe = await client.call("secrets.mask", { text }, { signal });
      masked ||= safe.count > 0 || safe.text !== text;
      result.push(show(safe.text));
    }
    return result;
  };
  const files = await review(copy);
  const commands = await review(setup);
  return {
    row,
    directories: p.executionDirectories.map(show),
    copy: files,
    setup: commands,
    masked,
    approved: p.approved,
  };
}

function PreviewRow({ item }: { item: Preview }) {
  const { member, check, name } = item.row;
  if (!check) return null;
  return (
    <section className={s.card}>
      <h3>
        {show(name)} · {show(member.role)}
      </h3>
      <div>{show(check.path ?? "")}</div>
      <div>
        기준 브랜치 {show(member.baseBranch)} · <code>{show(check.baseOid ?? "")}</code>
      </div>
      <div>
        도구 프로필 {show(member.profile)} · 프로그램 {show(check.command ?? "")} · {modeLabel(member.mode)}
      </div>
      <div>프로젝트 명령 {item.approved ? "승인됨" : "승인 불필요"}</div>
      <div>실행 위치 · {item.directories.join(" / ")}</div>
      <strong>복사 설정 {item.copy.length}개</strong>
      {item.copy.length > 0 && <pre>{item.copy.join("\n")}</pre>}
      <strong>준비 명령 {item.setup.length}개</strong>
      {item.setup.length > 0 && <pre>{item.setup.join("\n")}</pre>}
      {item.masked && <small>비밀 값이나 제어 문자를 가렸습니다. 실행할 때는 프로젝트 설정의 원문을 사용합니다.</small>}
    </section>
  );
}

export function Prepare({
  status,
  projects,
  close,
  submit,
  enabled,
}: {
  status: WorkspaceStatus;
  projects: string[];
  close(): void;
  submit(action: WorkspaceAction): void;
  enabled: boolean;
}) {
  const { client } = useRpcSession();
  const [items, set] = useState<Preview[]>();
  const [failure, fail] = useState("");
  const { id, name } = status.workspace;
  const [approval] = useState(() => ({
    id,
    expect: status.expect,
    projects,
    welcome: client.welcomeCount,
    snapshot: status,
  }));
  useEffect(() => {
    const request = new AbortController();
    const { signal } = request;
    const read = async () => {
      const selected = rows(approval.snapshot).filter(({ member }) => approval.projects.includes(member.projectId));
      if (!selected.length || selected.length !== approval.projects.length || selected.length > 4)
        throw new PreviewError("준비할 프로젝트를 다시 선택하세요.");
      const items: Preview[] = [];
      for (const row of selected) items.push(await preview(client, row, signal));
      const fresh = await client.call("workspaces.status", { id: approval.id }, { signal });
      if (
        fresh.workspace.id !== approval.id ||
        fresh.expect !== approval.expect ||
        selected.some(
          ({ member, check }) =>
            fresh.members.find((m) => m.projectId === member.projectId)?.configDigest !== check?.configDigest,
        ) ||
        fresh.workspace.version !== approval.snapshot.workspace.version
      ) {
        throw new PreviewError("도구나 준비 설정이 바뀌었습니다. 공간을 다시 확인하세요.");
      }
      if (!signal.aborted) set(items);
    };
    void read().catch((error) => {
      if (!signal.aborted)
        fail(
          error instanceof PreviewError
            ? error.message
            : "비밀 값이나 실행 설정을 확인할 수 없습니다. 연결과 잠금 상태를 확인하세요.",
        );
    });
    return () => request.abort();
  }, [approval, client]);
  const ready =
    enabled && !!items && !failure && approval.expect === status.expect && approval.welcome === client.welcomeCount;
  return (
    <Dialog
      open
      width={740}
      title="프로젝트 준비 확인"
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button onClick={close}>취소</Button>
          <Button
            variant="primary"
            disabled={!ready}
            onClick={() => {
              if (!ready || composing() || client.state !== "ready" || client.welcomeCount !== approval.welcome) return;
              submit({ id, expect: approval.expect, projects: approval.projects });
            }}
          >
            작업 폴더 만들고 도구 시작
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <p>
          {show(name)} · 선택한 프로젝트 {projects.length}개에 각각 작업 폴더를 만들고 아래 도구를 시작합니다. 지시문은
          비워 둡니다.
        </p>
        <p>일부 준비가 실패해도 이미 만든 작업과 파일은 남습니다.</p>
        <p>터미널은 도구의 기본 설정을 따릅니다. 이 공간에서 폴더의 도구 설정에 대한 추가 승인을 보내지 않습니다.</p>
        <p>대화에서 미리 허용하지 않은 도구 설정은 새 에이전트 작업에서 별도로 확인하세요.</p>
        {failure ? (
          <p role="alert">{failure}</p>
        ) : !items ? (
          <p role="status">실행 승인을 확인하는 중…</p>
        ) : (
          <>
            <small>{visibleTrustNote}</small>
            {items.map((item) => (
              <PreviewRow key={item.row.member.projectId} item={item} />
            ))}
          </>
        )}
      </div>
    </Dialog>
  );
}
