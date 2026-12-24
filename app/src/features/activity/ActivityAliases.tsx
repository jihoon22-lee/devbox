import { useId } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { compareRev, useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { useKept } from "../../workbench/kept";
import form from "../settings/SettingsForm.module.css";

interface Draft {
  expected: string[];
  value: string;
}

function problem(names: string[]) {
  if (names.length > 8) return "프로젝트마다 별칭은 8개까지 입력할 수 있습니다.";
  if (names.some((name) => Array.from(name).length > 64)) return "별칭 하나는 64자 이내로 입력하세요.";
  if (names.some((name) => !/[\p{L}\p{N}]/u.test(name))) return "별칭마다 글자나 숫자가 필요합니다.";
  if (names.some((name) => /[/\\\p{Cc}]/u.test(name))) return "경로 구분자와 제어 문자는 쓸 수 없습니다.";
  if (new Set(names.map((name) => name.toLowerCase())).size !== names.length)
    return "대소문자만 다른 별칭도 하나만 입력하세요.";
}

export function ActivityAliases() {
  const id = useId();
  const { state } = useRpcSession();
  // This tab owns the subscription. Reconcile changes missed while it was closed.
  const query = useRpcQuery("projects.activity_profiles", {}, { staleTime: 0 });
  const save = useRpcMutation("projects.set_activity_aliases");
  useTopicInvalidation("projects.changed", [["projects.activity_profiles", {}]]);
  const [choice, choose] = useKept<string | undefined>("aliases.choice", undefined);
  const [drafts, setDrafts] = useKept("aliases.drafts", () => new Map<string, Draft>());
  const items = query.data?.items ?? [];
  const project = choice ? items.find((p) => p.id === choice) : items[0];
  const draft = project && drafts.get(project.id);
  const current = project?.aliases.join("\n") ?? "";
  const saved = save.isSuccess && save.variables.id === project?.id ? save.variables.aliases.join("\n") : undefined;
  // An older list can stay visible until the commit notification or refetch arrives.
  const awaiting = saved !== undefined && save.data && query.data && compareRev(save.data.rev, query.data.rev) > 0;
  const text = draft?.value ?? (awaiting ? saved : current) ?? "";
  const aliases = text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  const stale = draft && draft.expected.join("\n") !== current;
  const validation = problem(aliases);
  const busy = save.isPending || !!awaiting;
  const disabled =
    busy || state !== "ready" || !!query.error || !!validation || stale || aliases.join("\n") === current;
  const discard = (projectId: string) =>
    setDrafts((old) => {
      const next = new Map(old);
      next.delete(projectId);
      return next;
    });
  // After the await, not a callback of `mutate`: that one is not called once the tab is hidden.
  const submit = async () => {
    if (!project || !draft || disabled) return;
    const sent = draft.value;
    try {
      await save.mutateAsync({ id: project.id, expected: draft.expected, aliases });
    } catch (error) {
      const code = error instanceof RpcError ? error.code : "";
      if (code === "projects.activity_aliases_changed" || code === "projects.not_found") void query.refetch();
      return;
    }
    // What was typed since the save began stays, on top of what was saved.
    setDrafts((old) => {
      const next = new Map(old);
      const now = next.get(project.id);
      if (now && now.value !== sent) next.set(project.id, { expected: aliases, value: now.value });
      else next.delete(project.id);
      return next;
    });
    void query.refetch();
  };
  return (
    <section aria-label="활동 기록 프로젝트별 별칭" className={form.controls}>
      <h3>프로젝트별 별칭</h3>
      <p>
        개인정보 규칙을 적용한 창 제목에서 프로젝트 경로를 먼저 찾습니다. 폴더명이나 별칭이 여러 프로젝트와 일치하면
        어느 쪽에도 시간을 더하지 않습니다.
      </p>
      {!query.data && !query.error && <p role="status">프로젝트를 불러오는 중…</p>}
      {query.error && (
        <p role="alert">
          {messageText(query.error.code, query.error.detail, query.error.diagnosticId)}{" "}
          <Button disabled={state !== "ready"} onClick={() => void query.refetch()}>
            다시 시도
          </Button>
        </p>
      )}
      {query.data && choice && !project && (
        <p role="alert">프로젝트 등록이 해제되었습니다. 다른 프로젝트를 선택하세요.</p>
      )}
      {query.data && !items.length && <p>프로젝트를 등록하면 창 제목에 쓰는 별칭을 지정할 수 있습니다.</p>}
      {items.length > 0 && (
        <label className={form.aliasField}>
          별칭을 설정할 프로젝트
          <select
            disabled={busy}
            value={project?.id ?? ""}
            onChange={(e) => {
              save.reset();
              choose(e.target.value);
            }}
          >
            {!project && (
              <option value="" disabled>
                프로젝트 선택
              </option>
            )}
            {items.map((row) => (
              <option key={row.id} value={row.id}>
                {row.path}
              </option>
            ))}
          </select>
        </label>
      )}
      {project && (
        <>
          <label className={form.aliasField}>
            창 제목 별칭
            <textarea
              disabled={busy}
              rows={4}
              value={text}
              aria-invalid={!!validation}
              aria-describedby={validation ? id + "-error" : id + "-hint"}
              onChange={(e) => {
                const value = e.target.value;
                choose(project.id);
                save.reset();
                setDrafts((old) =>
                  new Map(old).set(project.id, { expected: draft?.expected ?? project.aliases, value }),
                );
              }}
            />
          </label>
          <p id={id + "-hint"}>
            한 줄에 하나씩 8개까지, 각 64자 이내로 입력하세요. 모두 지우고 저장하면 별칭이 삭제됩니다. 이미 기록된
            시간은 바뀌지 않습니다.
          </p>
          {validation && (
            <p id={id + "-error"} role="alert">
              {validation}
            </p>
          )}
          {stale && !busy && (
            <div role="alert">
              <p>저장된 별칭이 바뀌었습니다. 현재 값과 입력한 내용을 비교해 주세요.</p>
              <p className={form.aliasValue}>{project.aliases.join(" · ") || "별칭 없음"}</p>
              <Button
                onClick={() => {
                  save.reset();
                  discard(project.id);
                }}
              >
                저장된 별칭 불러오기
              </Button>
              <Button
                onClick={() => {
                  save.reset();
                  setDrafts((old) => new Map(old).set(project.id, { expected: project.aliases, value: text }));
                }}
              >
                내 입력으로 계속 편집
              </Button>
            </div>
          )}
          <Button disabled={disabled} onClick={() => void submit()}>
            {save.isPending ? "저장 중…" : "별칭 저장"}
          </Button>
          {saved !== undefined && (awaiting || saved === current) && <p role="status">별칭을 저장했습니다.</p>}
          {save.error && !stale && (
            <p role="alert">{messageText(save.error.code, save.error.detail, save.error.diagnosticId)}</p>
          )}
        </>
      )}
    </section>
  );
}
