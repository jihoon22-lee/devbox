import { useState } from "react";
import type { Delegation, ToolProfile } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import s from "../Agents.module.css";
import { delegationState } from "./delegationText";
import { PairList } from "./PairList";
import { fromSeen, type PairDraft, sameTarget } from "./pairs";

interface Conflict {
  id: string;
  name: string;
  local?: PairDraft;
  remote?: PairDraft;
}
type Side = "local" | "remote";
function changed(before: PairDraft, next?: PairDraft) {
  return (
    !next ||
    next.confirm ||
    !sameTarget(before, next) ||
    before.name !== next.name ||
    before.step !== next.step ||
    before.recheck !== next.recheck ||
    before.label !== next.label ||
    before.note !== next.note
  );
}

/** Keep additions and independent edits. Never reuse a deleted id or a replaced confirmation. */
export function mergeTargets(base: Delegation, mine: PairDraft[], latest: Delegation, decisions: Record<string, Side>) {
  const conflicts: Conflict[] = [];
  const remote = latest.pairs.map(fromSeen);
  const pairs: PairDraft[] = [];
  for (const row of base.pairs) {
    const before = fromSeen(row);
    const { id, name } = row;
    const local = mine.find((p) => p.id === id);
    const other = remote.find((p) => p.id === id);
    let use = local;
    if (!changed(before, local)) use = other;
    // A remote confirmation may have replaced only the settings snapshot.
    else if (!local || changed(before, other)) {
      conflicts.push({ id, name, local, remote: other });
      if (decisions[id] === "remote") use = other;
      else if (
        local &&
        (!other || !sameTarget(local, other) || other.recheck !== before.recheck || other.step !== before.step)
      ) {
        use = { ...local, id: other?.id, confirm: false, mustConfirm: true };
      }
    }
    if (use) pairs.push(use);
  }
  pairs.push(...remote.filter((p) => !base.pairs.some((b) => b.id === p.id)), ...mine.filter((p) => !p.id));
  return { pairs, conflicts };
}

export function MergeReview({
  base,
  now,
  pairs,
  enabled,
  profiles,
  onAccept,
}: {
  base: Delegation;
  now: Delegation;
  pairs: PairDraft[];
  enabled: boolean;
  profiles: ToolProfile[];
  onAccept(pairs: PairDraft[], enabled: boolean): void;
}) {
  const [decisions, setDecisions] = useState<Record<string, Side>>({});
  const result = mergeTargets(base, pairs, now, decisions);
  const on = base.enabled === enabled ? now.enabled : enabled;
  return (
    <section className={s.form}>
      <strong>다른 창에서 바뀜</strong>
      <p>{delegationState(now.enabled)}</p>
      <PairList profiles={profiles} pairs={now.pairs.map(fromSeen)} />
      {result.conflicts.map(({ id, name, local, remote }) => (
        <fieldset key={id} className={s.places}>
          <legend>
            {name} ·{" "}
            {!local && remote
              ? "다른 창에 남아 있는 대상을 지울까요?"
              : "양쪽에서 바뀌었습니다. 남길 내용을 선택하세요."}
          </legend>
          {(["local", "remote"] as const).map((side) => {
            const pair = side === "local" ? local : remote;
            return (
              <div key={side}>
                <Button
                  aria-pressed={decisions[id] === side}
                  onClick={() => setDecisions({ ...decisions, [id]: side })}
                >
                  {!local && remote
                    ? side === "local"
                      ? "지우기"
                      : "그대로 두기"
                    : side === "local"
                      ? "내 변경 유지"
                      : "다른 창의 변경 유지"}
                </Button>
                {pair ? <PairList pairs={[pair]} profiles={profiles} /> : !remote && <p>대상 지우기</p>}
              </div>
            );
          })}
        </fieldset>
      ))}
      <Button disabled={result.conflicts.some((c) => !decisions[c.id])} onClick={() => onAccept(result.pairs, on)}>
        바뀐 설정 확인
      </Button>
    </section>
  );
}
