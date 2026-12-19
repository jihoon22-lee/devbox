/**
 * 환경 고르기·편집(`env/<이름>.json`). 고른 환경의 변수는 보내기·실행기·코드 생성이 쓴다.
 * 편집 상태는 루트별로 화면 메모리(store)에 두어 다시 그려져도 남고, 저장하지 않은 변경이 있으면
 * 다른 환경을 고르거나 새 환경을 만들기 전에 묻는다.
 * 검토하지 않은 프로젝트 환경 파일은 [검토하고 사용]으로 검토를 기록하기 전까지 송신·실행에 쓰지 않는다
 * (값 전체가 `{{secret:X}}`인 변수는 데몬이 비밀로 풀므로 저장소 파일이 사용자 비밀을 끌어낼 수 있다).
 */
import { useLayoutEffect, useRef, useState } from "react";
import type { CollectionRoot } from "../../../rpc/gen/rpc";
import { Banner, Button, ConfirmDialog } from "../../../ui";
import s from "./Api.module.css";
import { useApiBackend } from "./backend";
import { apiDraftWrite, beginApiRead, useApiClosing, useApiEditor } from "./editLock";
import {
  dirtyEnvDraftCount,
  type Editing,
  errorText,
  isDirtyEnv,
  newDraft,
  pairs,
  type RootDraft,
  resetEnvDrafts,
  savedNotice,
  snapshot,
  useEnvDrafts,
} from "./envDraftStore";
import { row } from "./model/draft";
import {
  type EnvFile,
  envFilePath,
  isEnvPath,
  markClearedSecrets,
  parseEnvFile,
  serializeEnvFile,
} from "./model/envFile";
import { ParamTable } from "./ParamTable";
import { DirtyMark } from "./RequestTabs";
import { creationPath, failedWrite, type WriteTarget, writeWarning } from "./saveOutcome";
import { rootKey, useApiTabs } from "./store";
import { bumpCollections, useCollections } from "./useCollections";

export { dirtyEnvDraftCount, resetEnvDrafts };

export function EnvEditor({ root }: { root: CollectionRoot }) {
  const backend = useApiBackend();
  const list = useCollections(root);
  const key = rootKey(root);
  const draft = useEnvDrafts((state) => state.byRoot[key]) ?? {};
  const { editing, notice } = draft;
  const [ask, setAsk] = useState<() => void>();
  const reads = useRef({ key, generation: 0 });
  useLayoutEffect(() => {
    const owner = { key, generation: 0 };
    reads.current = owner;
    setAsk(undefined);
    return () => {
      owner.generation++;
    };
  }, [key]);
  const files = list.items.filter((item) => isEnvPath(item.path));
  const dirty = isDirtyEnv(editing);

  const patch = (next: RootDraft | ((current: RootDraft) => RootDraft)) =>
    useEnvDrafts.setState((state) => {
      if (useApiClosing.getState()) return state;
      const current = state.byRoot[key] ?? {};
      return {
        byRoot: { ...state.byRoot, [key]: typeof next === "function" ? next(current) : { ...current, ...next } },
      };
    });
  // 활성 환경은 지금 보이는 루트의 초안에서만 발행한다. 이전 루트의 읽기는
  // 무효화하고, 쓰기 ACK는 원래 루트에 남겨 현재 송신·실행 입력을 덮지 않는다.
  useLayoutEffect(() => {
    useApiTabs
      .getState()
      .setEnvironment(
        editing
          ? { name: editing.name, variables: pairs(editing.rows), unreviewed: editing.unreviewed === true }
          : null,
      );
  }, [editing]);
  const apply = (next: Editing | undefined) => patch({ editing: next });
  // A final input event can arrive before React renders a write acknowledgement.
  const edit = (update: Partial<Pick<Editing, "name" | "rows">>) =>
    patch((current) =>
      current.editing && current.editing.draft === editing?.draft
        ? { ...current, editing: { ...current.editing, ...update } }
        : current,
    );
  /** 저장하지 않은 변경이 있으면 먼저 묻는다. */
  const guarded = (action: () => void) => {
    const revision = useEnvDrafts.getState().byRoot[key]?.editing;
    if (!isDirtyEnv(revision)) return action();
    setAsk(() => () => {
      if (useEnvDrafts.getState().byRoot[key]?.editing === revision) action();
    });
  };

  const load = async (path: string) => {
    const current = beginApiRead();
    if (!current) return;
    const owner = reads.current;
    const generation = ++owner.generation;
    // Immutable editing identity is the draft revision, including edits reverted
    // to their old text and save/review acknowledgements that advance metadata.
    const revision = useEnvDrafts.getState().byRoot[key]?.editing;
    const ownsRead = () =>
      current() &&
      reads.current === owner &&
      owner.key === key &&
      owner.generation === generation &&
      useEnvDrafts.getState().byRoot[key]?.editing === revision;
    patch({ notice: undefined });
    if (!path) return apply(undefined);
    try {
      const read = await backend.read(root, path);
      if (!ownsRead()) return;
      const file = parseEnvFile(read.text);
      const rows = file.variables.map((v) => row(v.name, v.value, v.enabled !== false));
      const secretIds = rows.filter((_, i) => file.variables[i]!.secret === true).map((r) => r.id);
      const unreviewed = root.kind === "project" && !read.reviewed;
      apply({
        draft: newDraft(),
        path,
        digest: read.digest,
        name: file.name,
        rows,
        secretIds,
        baseline: snapshot(file.name, rows),
        unreviewed,
      });
    } catch (error) {
      if (ownsRead()) patch({ notice: errorText(error, "환경 파일을 읽지 못했습니다.") });
    }
  };
  const confirmReview = apiDraftWrite(async () => {
    if (!editing?.path || !editing.digest) return;
    const target = editing;
    try {
      if (root.kind === "project") await backend.review(root, target.path!, target.digest!);
    } catch (error) {
      patch({ notice: errorText(error, "검토를 기록하지 못했습니다.") });
      return;
    }
    const latest = useEnvDrafts.getState().byRoot[key]?.editing;
    if (latest?.draft === target.draft && latest.path === target.path && latest.digest === target.digest)
      apply({ ...latest, unreviewed: false });
  });
  const createEnv = () =>
    patch({
      notice: undefined,
      editing: {
        draft: newDraft(),
        path: null,
        digest: null,
        name: "새 환경",
        rows: [],
        secretIds: [],
        baseline: snapshot("새 환경", []),
      },
    });

  const save = apiDraftWrite(async () => {
    if (!editing || editing.saving || useEnvDrafts.getState().byRoot[key]?.editing !== editing) return;
    // 쓰는 내용을 지금 고정한다. 쓰는 동안 고친 행은 dirty로 남는다.
    const target = editing;
    const isBlank = (r: { name: string; value: string }) => r.name.trim() === "" && r.value === "";
    const droppedBlankIds = new Set(target.rows.filter(isBlank).map((r) => r.id));
    const activeRows = target.rows.filter((r) => !droppedBlankIds.has(r.id));
    const file: EnvFile = {
      version: 1,
      name: target.name,
      variables: activeRows.map((r) => ({
        name: r.name,
        value: r.value,
        ...(target.secretIds.includes(r.id) && { secret: true as const }),
        ...(r.enabled ? {} : { enabled: false as const }),
      })),
    };
    let attempt: WriteTarget | undefined;
    try {
      const { text, cleared, clearedIndices } = serializeEnvFile(file);
      const clearedRowIds = new Set(clearedIndices.map((i) => activeRows[i]!.id));
      const clearedValues = new Map(activeRows.filter((r) => clearedRowIds.has(r.id)).map((r) => [r.id, r.value]));
      const writtenRows = activeRows.map((r) => (clearedRowIds.has(r.id) ? { ...r, value: "" } : r));
      const used = new Set(list.items.map((item) => item.path.toLowerCase()));
      const path =
        target.path ?? creationPath(target.unconfirmed, target.name, used, () => envFilePath(target.name, used));
      const expect = target.digest ? { kind: "digest" as const, digest: target.digest } : { kind: "absent" as const };
      attempt = { path, name: target.name, kind: expect.kind };
      apply({
        ...target,
        saving: attempt,
        secretIds: markClearedSecrets(target.secretIds, activeRows, cleared, clearedIndices),
      });
      const written = await backend.write(root, path, text, expect);
      let reviewed = root.kind !== "project";
      let reviewError: unknown;
      if (root.kind === "project") {
        try {
          await backend.review(root, path, written.digest);
          reviewed = true;
        } catch (error) {
          reviewError = error;
        }
      }
      const latest = useEnvDrafts.getState().byRoot[key]?.editing;
      const current = latest?.saving === attempt;
      if (current) {
        const syncedRows = latest.rows
          .filter((r) => !(droppedBlankIds.has(r.id) && isBlank(r)))
          .map((r) => (clearedValues.get(r.id) === r.value ? { ...r, value: "" } : r));
        apply({
          ...latest,
          saving: undefined,
          unconfirmed: undefined,
          path,
          digest: written.digest,
          rows: syncedRows,
          baseline: snapshot(target.name, writtenRows),
          unreviewed: !reviewed,
        });
      }
      patch({
        notice: reviewError
          ? errorText(reviewError, "환경은 저장했지만 검토를 기록하지 못했습니다.")
          : savedNotice(cleared, current ? undefined : target.name),
      });
      bumpCollections();
    } catch (error) {
      if (attempt) {
        const latest = useEnvDrafts.getState().byRoot[key]?.editing;
        if (latest?.saving !== attempt) return;
        apply({ ...latest, ...failedWrite(attempt, error) });
      }
      patch({ notice: errorText(error, "환경 형식이 올바르지 않습니다.") });
    }
  });

  return (
    <div className={s.table} {...useApiEditor()}>
      <div className={s.bar}>
        <label className={s.bar}>
          환경
          <select
            className={s.select}
            value={editing?.path ?? ""}
            onChange={(event) => {
              const path = event.target.value;
              guarded(() => void load(path));
            }}
          >
            <option value="">환경 없음</option>
            {files.map((item) => (
              <option key={item.path} value={item.path}>
                {item.path.slice(4, -5)}
              </option>
            ))}
          </select>
        </label>
        {dirty && <DirtyMark />}
        <Button size="sm" variant="ghost" onClick={() => guarded(createEnv)}>
          새 환경
        </Button>
      </div>
      {editing?.unreviewed && (
        <Banner
          tone="warn"
          actions={
            <Button size="sm" onClick={() => void confirmReview()}>
              검토하고 사용
            </Button>
          }
        >
          이 PC에서 검토하지 않은 프로젝트 환경입니다. 값의 비밀 참조를 확인하기 전에는 보내기·실행에 쓰지 않습니다.
        </Banner>
      )}
      {editing && (
        <>
          {!editing.path && (
            <input
              className={s.input}
              aria-label="환경 이름"
              value={editing.name}
              onChange={(event) => edit({ name: event.target.value })}
            />
          )}
          <ParamTable label="변수" rows={editing.rows} onChange={(rows) => edit({ rows })} />
          <div>
            <Button size="sm" disabled={!editing.name.trim() || !!editing.saving} onClick={() => void save()}>
              환경 저장
            </Button>
          </div>
        </>
      )}
      {editing?.unconfirmed && (
        <Banner
          tone="warn"
          actions={
            editing.path && (
              <Button size="sm" disabled={!!editing.saving} onClick={() => guarded(() => void load(editing.path!))}>
                다시 읽기
              </Button>
            )
          }
        >
          {writeWarning(editing.unconfirmed, editing.path)}
        </Banner>
      )}
      {notice && (
        <p role="status" className={s.muted}>
          {notice}
        </p>
      )}
      <ConfirmDialog
        open={!!ask}
        title="환경 변경을 버릴까요?"
        body="저장하지 않은 환경 변경은 사라집니다."
        confirmLabel="변경 버리기"
        onCancel={() => setAsk(undefined)}
        onConfirm={() => {
          const action = ask;
          setAsk(undefined);
          action?.();
        }}
      />
    </div>
  );
}
