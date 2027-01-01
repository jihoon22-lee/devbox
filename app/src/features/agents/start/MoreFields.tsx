import { type ReactNode, useId, useState } from "react";
import s from "../Agents.module.css";
import { BranchNameField, type useBranchName } from "../BranchName";
import { CriteriaFields } from "../criteria/Fields";
import { criteriaProblem } from "../criteria/model";
import type { StartDraft } from "./startDraft";

/** Why a title cannot be sent, or null. A blank one is left to the daemon. */
export function titleProblem(title: string) {
  if (/[\x00-\x1f\x7f-\x9f]/.test(title)) return "제목에 제어 문자가 있습니다. 제목을 지우고 다시 입력해 주세요.";
  return [...title.trim()].length > 120 ? "제목을 120자 이내로 줄여 주세요." : null;
}

/** Refusals of `agents.start` that ask for another title, branch name or value. */
const REFUSALS = ["agents.title_invalid", "agents.slug_exhausted", "agents.branch_exists", "agents.setting_unknown"];

/** The fields a start rarely needs. A wrong value among them keeps the section open. */
export function MoreFields({
  draft,
  onChange,
  titleProblem,
  branch,
  refusal,
  line,
  settings,
  missing,
  sending,
}: {
  draft: StartDraft;
  onChange: (patch: Partial<StartDraft>) => void;
  titleProblem: string | null;
  branch: ReturnType<typeof useBranchName>;
  /** Why the last start was refused. */
  refusal: { code: string } | null;
  /** The values of a conversation, read also while the section is folded. */
  line?: string;
  /** Their fields. */
  settings?: ReactNode;
  /** One of them cannot be chosen any more. */
  missing: boolean;
  sending?: boolean;
}) {
  const uid = useId();
  const wrong = !!titleProblem || !!branch.problem || missing || !!criteriaProblem(draft.criteria);
  const [open, setOpen] = useState(wrong || !!draft.past);
  if (wrong && !open) setOpen(true);
  // Opened once per refusal, so the user can close it again.
  const [seen, setSeen] = useState(refusal);
  if (refusal !== seen) {
    setSeen(refusal);
    if (refusal && REFUSALS.includes(refusal.code)) setOpen(true);
  }
  return (
    <details className={s.more} open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary onClick={(event) => wrong && event.preventDefault()}>
        <span>자세히</span>
        {line && <span className={s.line}> {line}</span>}
      </summary>
      <div className={s.field}>
        <label htmlFor={`${uid}-title`}>제목</label>
        <input
          id={`${uid}-title`}
          placeholder={draft.past ? "비우면 앞의 대화 제목" : "비우면 지시문의 첫 줄"}
          readOnly={sending}
          value={draft.title}
          onChange={(event) => onChange({ title: event.target.value })}
          aria-invalid={titleProblem ? true : undefined}
          aria-describedby={titleProblem ? `${uid}-title-problem` : undefined}
        />
        {titleProblem && (
          <p id={`${uid}-title-problem`} className={s.problem}>
            {titleProblem}
          </p>
        )}
      </div>
      {settings}
      <CriteriaFields
        creating
        items={draft.criteria ?? []}
        onChange={(criteria) => onChange({ criteria })}
        disabled={sending}
      />
      {draft.kind === "worktree" && (
        <>
          <div className={s.field}>
            <label htmlFor={`${uid}-base`}>기준 브랜치</label>
            <input
              readOnly={sending}
              id={`${uid}-base`}
              placeholder="비우면 현재 브랜치"
              value={draft.baseBranch}
              onChange={(event) => onChange({ baseBranch: event.target.value })}
            />
          </div>
          <BranchNameField branch={branch} readOnly={sending} />
        </>
      )}
    </details>
  );
}
