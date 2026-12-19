/**
 * 저장(`expect: digest`)과 새 요청으로 저장(`expect: absent`). 순서:
 * ① 이 PC에서 검토하지 않은 프로젝트 파일이면 첫 저장 전에 검토 확인(저장하면 그 digest로 검토를 기록하므로)
 * ② 정화로 새로 가릴 값이 있으면 [비밀로 옮기기]·[가리고 저장]·[취소]
 * ③ 쓰기, 프로젝트 루트는 쓴 digest로 검토 기록. 충돌이면 [다시 읽기]를 보인다.
 */
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { CollectionExpect } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { SendFailure, useApiBackend } from "./backend";
import { apiDraftWrite, beginApiRead, holdRequestName, useApiClosing } from "./editLock";
import type { RequestDraft } from "./model/draft";
import { fileFromDraft } from "./model/fileDraft";
import { requestFilePath, serializeRequestFile } from "./model/requestFile";
import { applyMoves, MoveSecretsError, moveToSecrets, type SecretMove } from "./moveSecrets";
import { creationPath, failedWrite, type WriteTarget, writeWarning } from "./saveOutcome";
import { type ApiTab, takenByAnotherTab, useApiTabs } from "./store";
import { bumpCollections } from "./useCollections";

interface NameOwner {
  release(): void;
  step: "edit" | "list" | "review" | "mask" | "write";
}
interface Target {
  source: ApiTab;
  owner?: NameOwner;
  path: string;
  name: string;
  expect: CollectionExpect;
}
export interface PendingMask {
  target: Target;
  masked: string[];
}

const failureText = (error: unknown) =>
  error instanceof SendFailure
    ? messageText(error.code as never, error.detail, error.diagnosticId)
    : "저장하지 못했습니다.";

export function useSave(tab: ApiTab | undefined) {
  const backend = useApiBackend();
  const [pending, setPending] = useState<PendingMask | null>(null);
  const [pendingReview, setPendingReview] = useState<Target | null>(null);
  const [nameStep, setNameStep] = useState<{ step: "edit" | "list" | "retry"; source: ApiTab }>();
  const [editedName, setEditedName] = useState<string>();
  const retry = tab?.unconfirmed?.kind === "absent" ? tab.unconfirmed : undefined;
  const initialName = retry?.name ?? (tab?.path ? `${tab.name} 복사` : (tab?.name ?? ""));
  const naming = useRef<NameOwner | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  // 같은 탭의 저장이 겹치지 않게(Ctrl+S 연타) 동기로 막는다. 화면 상태 `busy`는 버튼 표시용이다.
  const writing = useRef(false);

  // The input stays local. Claim its protection before any async work or React state update.
  const claimName = (): NameOwner => (naming.current ??= { release: holdRequestName(), step: "edit" });
  const dropName = useCallback(() => {
    naming.current?.release();
    naming.current = undefined;
  }, []);
  useLayoutEffect(() => dropName, [dropName]);
  function finishName(owner?: NameOwner, retry = false) {
    if (!owner || naming.current !== owner) return;
    const source = retry && current();
    if (source) {
      owner.step = "edit";
      setNameStep({ step: "retry", source });
    } else {
      dropName();
      setNameStep(undefined);
      setEditedName(undefined);
    }
  }

  // A dialog can still dispatch events until React commits its successor.
  const atStep = (target: Target, step: NameOwner["step"]) =>
    !target.owner || (naming.current === target.owner && target.owner.step === step);
  const current = () =>
    useApiClosing.getState() ? undefined : useApiTabs.getState().tabs.find((t) => t.id === tab?.id);
  const serialize = (t: ApiTab, draft: RequestDraft, name: string) =>
    serializeRequestFile(fileFromDraft(draft, name), t.root, t.parsed?.raw);
  const notify = (t: ApiTab, error: unknown) =>
    useApiTabs.getState().updateById(t.id, {
      notice: failureText(error),
      conflict: error instanceof SendFailure && error.code === "api.collection_conflict" && !!t.path,
    });

  // A late read, edit or review cannot borrow consent from an earlier dialog.
  function checkedSource(target: Target) {
    const t = current();
    if (!t) return finishName(target.owner);
    const taken = target.expect.kind === "absent" && takenByAnotherTab(t, target.path);
    if (!taken && t === target.source) return t;
    useApiTabs.getState().updateById(t.id, {
      conflict: false,
      notice: taken
        ? "다른 탭에서 같은 파일을 편집하거나 저장 중입니다. 해당 탭을 확인하거나 다른 이름을 입력해 주세요."
        : "확인하는 동안 요청이 바뀌었습니다. 내용을 확인한 뒤 다시 저장해 주세요.",
    });
    finishName(target.owner, true);
  }

  /** 쓰는 초안을 지금 고정한다. 응답이 온 뒤의 store 초안이 아니라 이 초안으로 `saved`를 계산한다. */
  /** 거짓이면 쓰지 않았다(탭이 없거나 다른 저장이 진행 중). */
  const write = apiDraftWrite(async (target: Target, draft?: RequestDraft): Promise<boolean> => {
    const t = checkedSource(target);
    if (!t || t.saving || writing.current) {
      finishName(target.owner, true);
      return false;
    }
    writing.current = true;
    setBusy(true);
    let attempt: WriteTarget | undefined;
    try {
      if (draft) useApiTabs.getState().setDraftById(t.id, draft);
      const snapshot = draft ?? t.draft;
      const { text } = serialize(t, snapshot, target.name);
      attempt = { name: target.name, path: target.path, kind: target.expect.kind };
      useApiTabs.getState().updateById(t.id, { saving: attempt });
      const written = await backend.write(t.root, target.path, text, target.expect);
      if (current()?.saving !== attempt) {
        finishName(target.owner);
        return true;
      }
      // Commit the written revision before review. A failed review must never retry file creation.
      const bound = useApiTabs
        .getState()
        .markSaved(t.id, { path: target.path, name: target.name, digest: written.digest, text, draft: snapshot });
      finishName(target.owner);
      if (bound && t.root.kind === "project") {
        const saved = current();
        const reviewed = await backend.review(t.root, target.path, written.digest).then(
          () => true,
          () => false,
        );
        const latest = current();
        if (
          latest?.path === target.path &&
          latest.digest === written.digest &&
          latest.parsed === saved?.parsed &&
          !latest.reviewed
        ) {
          useApiTabs.getState().updateById(
            t.id,
            reviewed
              ? { reviewed: true }
              : {
                  notice: "요청은 저장했지만 검토를 기록하지 못했습니다. 다시 저장하거나 보내기 전에 검토하세요.",
                },
          );
        }
      }
      bumpCollections();
    } catch (error) {
      if (attempt) {
        if (current()?.saving !== attempt) {
          finishName(target.owner);
          return true;
        }
        useApiTabs.getState().updateById(t.id, failedWrite(attempt, error));
      }
      notify(t, error);
      finishName(target.owner, true);
    } finally {
      writing.current = false;
      setBusy(false);
    }
    return true;
  });

  /** 옮긴 참조를 지금 초안에 반영하고 알린다(옮기는 동안 고친 내용은 덮지 않음). */
  function keepEdits(t: ApiTab, moves: SecretMove[], notice: string) {
    const latest = current();
    if (!latest) return;
    useApiTabs.getState().setDraftById(t.id, applyMoves(latest.draft, moves));
    const names = moves.map((move) => move.reference.slice(9, -2));
    useApiTabs
      .getState()
      .updateById(t.id, { notice: `${notice}${names.length ? ` 옮긴 비밀: ${names.join(", ")}` : ""}` });
  }

  function checkMasks(target: Target) {
    const t = checkedSource(target);
    if (!t) return;
    try {
      const { masked } = serialize(t, t.draft, target.name);
      if (target.owner) target.owner.step = masked.length ? "mask" : "write";
      if (masked.length) setPending({ target, masked });
      else void write(target);
    } catch (error) {
      notify(t, error);
      finishName(target.owner, true);
    }
  }

  function start(target: Target) {
    const t = checkedSource(target);
    if (!t) return;
    if (!t.reviewed) {
      if (target.owner) target.owner.step = "review";
      setPendingReview(target);
    } else checkMasks(target);
  }

  return {
    busy: busy || !!tab?.saving,
    pending,
    pendingReview: pendingReview !== null,
    askName: nameStep !== undefined,
    listing: nameStep?.step === "list",
    name: editedName ?? initialName,
    nameError:
      [nameStep?.step === "retry" && tab?.notice, retry && writeWarning(retry, null)].filter(Boolean).join(" ") ||
      undefined,
    changeName(value: string) {
      if (!nameStep || (naming.current && naming.current.step !== "edit") || useApiClosing.getState()) return;
      if (value === initialName) dropName();
      else claimName();
      setEditedName(value);
    },
    save() {
      const t = current();
      if (!t || naming.current || nameStep) return;
      if (!t.path || !t.digest) setNameStep({ step: "edit", source: t });
      else start({ source: t, path: t.path, name: t.name, expect: { kind: "digest", digest: t.digest } });
    },
    saveAsNew() {
      const source = current();
      if (!naming.current && !nameStep && source) setNameStep({ step: "edit", source });
    },
    cancelName() {
      if (naming.current && naming.current.step !== "edit" && naming.current.step !== "list") return;
      dropName();
      setNameStep(undefined);
      setEditedName(undefined);
    },
    async confirmName(name: string) {
      const t = current();
      if (!t || !nameStep || (naming.current && naming.current.step !== "edit")) return;
      const owner = claimName();
      owner.step = "list";
      setNameStep({ ...nameStep, step: "list" });
      try {
        const listed = await backend.list(t.root).catch(() => ({ items: [] }));
        // Listing is a cancellable read. An abandoned answer must never start a write.
        if (naming.current !== owner) return;
        const used = new Set(listed.items.map((item) => item.path.toLowerCase()));
        const folder = t.path?.includes("/") ? t.path.slice(0, t.path.lastIndexOf("/")) : "";
        setNameStep(undefined);
        const path = creationPath(retry, name, used, () => requestFilePath(name, folder, used));
        start({ source: nameStep.source, owner, path, name, expect: { kind: "absent" } });
      } catch (error) {
        if (naming.current !== owner) return;
        notify(t, error);
        finishName(owner, true);
      }
    },
    cancelReview() {
      if (!pendingReview || !atStep(pendingReview, "review")) return;
      finishName(pendingReview.owner);
      setPendingReview(null);
    },
    confirmReview() {
      if (!pendingReview || !atStep(pendingReview, "review")) return;
      setPendingReview(null);
      checkMasks(pendingReview);
    },
    async reload(confirmed: ApiTab) {
      const t = current();
      const valid = beginApiRead();
      if (t !== confirmed || t.saving || !t.path || !valid) return;
      // A new edit, save, tab close or exit round ends this read's ownership.
      const ownsRead = () => valid() && current() === t;
      try {
        const file = await backend.read(t.root, t.path);
        if (ownsRead()) useApiTabs.getState().reload(t.id, file);
      } catch (error) {
        if (ownsRead()) notify(t, error);
      }
    },
    cancelMask() {
      if (!pending || !atStep(pending.target, "mask")) return;
      finishName(pending.target.owner);
      setPending(null);
    },
    maskAndSave() {
      if (!pending || !atStep(pending.target, "mask")) return;
      if (pending.target.owner) pending.target.owner.step = "write";
      setPending(null);
      void write(pending.target);
    },
    moveAndSave: apiDraftWrite(async () => {
      if (!pending || !atStep(pending.target, "mask")) return;
      if (pending.target.owner) pending.target.owner.step = "write";
      setPending(null);
      const t = checkedSource(pending.target);
      if (!t) return;
      const before = t.draft;
      try {
        const moved = await moveToSecrets(backend, before, pending.target.name, pending.masked);
        // 옮기는 동안 고쳤거나 다른 이름으로 저장됐거나 다른 저장이 진행 중이면 쓰지 않는다.
        // 어느 경우든 만든 비밀은 참조로 반영해 평문이 초안에 남거나 비밀이 고아가 되지 않게 한다.
        const latest = current();
        const blocked = "다른 저장이 진행 중이라 저장하지 않았습니다. 끝난 뒤 다시 저장해 주세요.";
        if (latest?.key !== t.key)
          keepEdits(t, moved.moves, "옮기는 동안 다른 파일로 저장되어 이 내용은 저장하지 않았습니다.");
        else if (latest.draft !== before)
          keepEdits(t, moved.moves, "옮기는 동안 내용이 바뀌어 저장하지 않았습니다. 확인한 뒤 다시 저장해 주세요.");
        else if (await write(pending.target, moved.draft)) return;
        else keepEdits(t, moved.moves, blocked);
        finishName(pending.target.owner, true);
      } catch (error) {
        if (error instanceof MoveSecretsError)
          // 이미 만든 비밀은 그 참조로 바꿔 두고, 파일은 저장하지 않는다.
          keepEdits(
            t,
            error.moves,
            `비밀로 옮기다 멈췄습니다. 파일은 저장하지 않았습니다.${
              error.created.length ? ` 이미 만든 비밀: ${error.created.join(", ")}` : ""
            }`,
          );
        else notify(t, error);
        finishName(pending.target.owner, true);
      }
    }),
  };
}
