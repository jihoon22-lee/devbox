import { useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useStore } from "zustand";
import type { BundleHeader } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, ConfirmDialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { shown } from "../chat/unseen";
import s from "./Context.module.css";
import { Material } from "./material";
import { bytes, nameOf } from "./model";
import { type Entry, shelf } from "./shelf";
import { verifySelection } from "./sources";
import { WorkflowReference } from "./WorkflowReference";

export function useLibrary(preselect?: string) {
  const { client, state } = useRpcSession();
  const cache = shelf(client);
  const items = useStore(cache, (state) => state.items);
  const [keys, select] = useState<string[]>(preselect ? [preselect] : []);
  const [id, setId] = useState("");
  const [recipeKey, setRecipe] = useState("");
  const list = useRpcQuery("agents.bundles", {}, { refetchOnMount: "always" });
  const bundle = useRpcQuery("agents.bundle", { id }, { enabled: !!id, refetchOnMount: "always", staleTime: 0 });
  useTopicInvalidation("agents.bundles_changed", [["agents.bundles"], ["agents.bundle"]]);
  const current = list.data?.items.find((row) => row.id === id);
  const canRemove = !!current && state === "ready" && !list.isFetching && !list.error;
  const saved =
    canRemove &&
    !bundle.isFetching &&
    !bundle.error &&
    current &&
    current.version === bundle.data?.version &&
    id === bundle.data?.id
      ? bundle.data
      : undefined;
  const version = saved ? `${saved.id}:${saved.version}` : "";
  const entries: Entry[] = useMemo(
    () => [...items, ...(saved?.sources ?? []).map((source, i) => ({ key: `${version}:${i}`, source }))],
    [items, saved, version],
  );
  const sources = entries.filter((item) => keys.includes(item.key)).map((item) => item.source);
  const recipe = (version && recipeKey === version && saved?.recipe) || undefined;
  const choose = (value: string) => {
    setId(value);
    setRecipe("");
    select(keys.filter((key) => items.some((item) => item.key === key)));
  };
  const drop = (key: string) => {
    cache.setState({ items: cache.getState().items.filter((row) => row.key !== key) });
    select(keys.filter((k) => k !== key));
  };
  const busy = !!id && (list.isFetching || bundle.isFetching);
  const ready = state === "ready" && !busy && (!id || (!!saved && !list.error && !bundle.error));
  const size = sources.reduce((n, source) => n + bytes(source.excerpt), 0);
  const stale = !!(
    keys.some((key) => !entries.some((entry) => entry.key === key)) ||
    (recipeKey && recipeKey !== version)
  );
  const [checking, setChecking] = useState(false);
  const [failure, setFailure] = useState(false);
  const active = useRef(false);
  const key = JSON.stringify([sources, recipe, ready, stale, version, client.welcomeCount]);
  const latest = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    latest.current = key;
    return () => {
      latest.current = undefined;
    };
  }, [key]);
  const available =
    !checking && ready && !stale && sources.length <= 20 && size <= 256 * 1024 && !!(sources.length || recipe);
  const checked = async () => {
    if (active.current || !available || composing()) return false;
    active.current = true;
    setFailure(false);
    setChecking(true);
    const generation = client.welcomeCount;
    try {
      await verifySelection(client, sources, recipe);
      if (client.welcomeCount !== generation || client.state !== "ready" || key !== latest.current || composing())
        throw new Error("changed");
      return true;
    } catch {
      setFailure(true);
      return false;
    } finally {
      setChecking(false);
      active.current = false;
    }
  };
  return {
    id,
    choose,
    list,
    bundle,
    checked,
    checking,
    failure,
    saved,
    version,
    entries,
    keys,
    select,
    sources,
    recipe,
    setRecipe,
    drop,
    size,
    busy,
    ready: ready && !stale,
    available,
    canRemove,
    stale,
  };
}

type Library = ReturnType<typeof useLibrary>;
export function Selection({ lib, canUseRecipe = true }: { lib: Library; canUseRecipe?: boolean }) {
  const { id, choose, list, bundle, saved, entries, keys, select, sources, recipe, size } = lib;
  return (
    <div className={s.stack}>
      {lib.failure && (
        <p role="alert">
          자료, 연결 또는 가려야 할 내용이 바뀌었습니다. 원본과 비밀 저장소를 확인한 뒤 다시 선택하세요.
        </p>
      )}
      {lib.checking && <p role="status">가릴 내용을 확인하고 있습니다.</p>}
      <label>
        저장한 자료 묶음
        <select disabled={!list.data} value={id} onChange={(e) => choose(e.target.value)}>
          <option value="">이 창에 담은 자료</option>
          {list.data?.items.map((row) => (
            <option value={row.id} key={row.id}>
              {shown(row.name)} · {row.count}개 · {shown(row.projectId ?? "공통")}
              {row.hasRecipe ? " · 작업 구성" : ""}
            </option>
          ))}
        </select>
      </label>
      {(list.error || (id && (bundle.error || (!lib.busy && !saved)))) && (
        <p role="alert">
          저장한 자료를 다시 확인하세요.{" "}
          <Button
            size="sm"
            onClick={() => {
              void list.refetch();
              if (id) void bundle.refetch();
            }}
          >
            다시 읽기
          </Button>
        </p>
      )}
      {lib.stale && !lib.busy && saved && (
        <p role="alert">
          자료가 변경됐습니다.{" "}
          <Button size="sm" onClick={() => lib.choose(id)}>
            이전 선택 지우기
          </Button>
        </p>
      )}
      {lib.busy && <p role="status">자료 묶음을 읽고 있습니다.</p>}
      {saved?.recipe && canUseRecipe && (
        <div className={s.group}>
          <label>
            <input
              type="checkbox"
              checked={!!recipe}
              onChange={(e) => lib.setRecipe(e.target.checked ? lib.version : "")}
            />{" "}
            지시문·도구·완료 조건도 사용
          </label>
          <details className={s.details}>
            <summary>작업 구성 보기</summary>
            <div>
              {shown(saved.recipe.profile ?? "직접 선택")} · 조건 {saved.recipe.criteria.length}개
            </div>
            <pre>{saved.recipe.instruction}</pre>
            {saved.recipe.workflowId && <WorkflowReference value={saved.recipe.workflowId} />}
            <p>과거 권한과 완료 표시는 가져오지 않습니다.</p>
          </details>
        </div>
      )}
      {entries.length > 0 ? (
        <div className={s.line}>
          <Button size="sm" onClick={() => select(entries.map((row) => row.key))}>
            모두 선택
          </Button>
          <Button size="sm" onClick={() => select([])}>
            선택 해제
          </Button>
          <span>
            선택 {sources.length}개 · {size.toLocaleString("ko")}바이트
          </span>
        </div>
      ) : (
        !lib.busy && <p>대화, 파일, 변경 부분, 로그, 검사 또는 노트에서 [참고 자료에 담기]를 선택하세요.</p>
      )}
      {(sources.length > 20 || size > 256 * 1024) && (
        <p role="alert">자료는 20개, 합계 256 KiB까지 선택할 수 있습니다.</p>
      )}
      {entries.map(({ key, source }) => (
        <div className={s.line} key={key}>
          <input
            type="checkbox"
            aria-label={nameOf(source)}
            checked={keys.includes(key)}
            onChange={(e) => select(e.target.checked ? [...keys, key] : keys.filter((k) => k !== key))}
          />
          <Material source={source} />
          {!key.includes(":") ? (
            <Button size="sm" aria-label={nameOf(source) + " 담기 취소"} onClick={() => lib.drop(key)}>
              빼기
            </Button>
          ) : (
            <span className={s.hint}>저장됨</span>
          )}
        </div>
      ))}
    </div>
  );
}

export function SaveSelection({ lib, projectId }: { lib: Library; projectId: string | null }) {
  const [name, setName] = useState("");
  const [remove, setRemove] = useState<BundleHeader>();
  const [replacing, setReplacing] = useState<BundleHeader>();
  const [next, setNext] = useState(() => crypto.randomUUID());
  const [status, setStatus] = useState("");
  const save = useRpcMutation("agents.save_bundle"),
    del = useRpcMutation("agents.delete_bundle");
  const qc = useQueryClient();
  const item = lib.list.data?.items.find((row) => row.id === lib.id);
  const disabled = save.isPending || del.isPending;
  const allowed = !disabled && lib.available && !!name.trim() && bytes(name.trim()) <= 256;
  const update = async (chosen?: BundleHeader) => {
    if (
      !allowed ||
      (chosen && (chosen.id !== item?.id || chosen.version !== item.version || projectId !== item.projectId))
    )
      return;
    setReplacing(undefined);
    const body = {
      id: chosen?.id ?? next,
      name: name.trim(),
      version: chosen?.version ?? 0,
      projectId,
      sources: lib.sources,
      recipe: lib.recipe ?? null,
    };
    try {
      await save.mutateAsync(body);
      setNext(crypto.randomUUID());
      setStatus("선택한 자료 묶음을 저장했습니다.");
      setName("");
      void qc.invalidateQueries({ queryKey: ["agents.bundles"] });
      if (chosen) void qc.invalidateQueries({ queryKey: ["agents.bundle", { id: chosen.id }] });
    } catch {
      setStatus("저장 결과를 확인하지 못했습니다. 최신 자료와 비밀 저장소를 확인하세요.");
    }
  };
  const erase = async () => {
    if (!remove || disabled || !lib.canRemove || item?.id !== remove.id || item.version !== remove.version) return;
    const entry = remove;
    setRemove(undefined);
    try {
      await del.mutateAsync({ id: entry.id, version: entry.version });
      lib.choose("");
      setStatus("저장한 묶음을 지웠습니다.");
      qc.removeQueries({ queryKey: ["agents.bundle", { id: entry.id }] });
      void qc.invalidateQueries({ queryKey: ["agents.bundles"] });
    } catch {
      setStatus("삭제 결과를 확인하지 못했습니다. 다시 읽어 보세요.");
    }
  };
  return (
    <details className={s.details}>
      <summary>선택한 자료 묶음 저장·관리</summary>
      <div className={s.line}>
        <label>
          묶음 이름
          <input value={name} disabled={disabled} onChange={(e) => setName(e.target.value)} />
        </label>
        <Button size="sm" disabled={!allowed} onClick={() => void update()}>
          새 묶음으로 저장
        </Button>
        {item && item.projectId === projectId && (
          <Button size="sm" disabled={!allowed} onClick={() => setReplacing(item)}>
            선택한 묶음 바꾸기
          </Button>
        )}
        {item && (
          <Button size="sm" disabled={!lib.canRemove || disabled} onClick={() => setRemove(item)}>
            묶음 삭제
          </Button>
        )}
      </div>
      {status && <p role="status">{status}</p>}
      {remove && (
        <ConfirmDialog
          open
          title="자료 묶음 삭제"
          body={`‘${shown(remove.name)}’의 저장한 내용만 지웁니다. 원본은 남습니다.`}
          confirmLabel="삭제"
          disabled={!lib.canRemove || disabled || item?.id !== remove.id || item.version !== remove.version}
          onConfirm={() => void erase()}
          onCancel={() => setRemove(undefined)}
        />
      )}
      {replacing && (
        <ConfirmDialog
          open
          title="자료 묶음 바꾸기"
          body={`‘${shown(replacing.name)}’을 바꿉니다. 지금 선택한 자료 ${lib.sources.length}개와 ${lib.recipe ? "작업 구성만" : "이름만"} 남고 선택하지 않은 항목은 사라집니다.`}
          confirmLabel="바꾸기"
          disabled={!allowed || item?.version !== replacing.version}
          onCancel={() => setReplacing(undefined)}
          onConfirm={() => void update(replacing)}
        />
      )}
    </details>
  );
}
