import { useQueryClient } from "@tanstack/react-query";
import type { ChatSupport, Rights, ToolProfile } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { Button } from "../../../ui";
import { useOptionalProjectData } from "../../projects/ProjectData";
import s from "../Agents.module.css";
import { numbered, shown } from "../chat/unseen";
import { toolLabel } from "../model";
import { valueName } from "../start/chatMode";
import { recheckText, stepText, wider } from "./delegationText";
import { fits, type PairDraft, sameTarget } from "./pairs";

export function PairList({
  pairs,
  profiles,
  onEdit,
  onRemove,
  current,
  parent,
}: {
  pairs: PairDraft[];
  profiles: ToolProfile[];
  onEdit?: (index: number, recheck: boolean) => void;
  onRemove?: (index: number) => void;
  current?: PairDraft[];
  parent?: Rights;
}) {
  const qc = useQueryClient();
  const projects = useOptionalProjectData()?.data?.items;
  if (!pairs.length) return null;
  return (
    <ul className={s.form}>
      {pairs.map((pair, index) => {
        const { name, place, profile, settings, recheck, label, note, step } = pair;
        const support = qc.getQueryData<ChatSupport>(["agents.capabilities", { profile }]);
        const other = current?.find((p) => p.id === pair.id);
        const changed =
          current && (!other || !sameTarget(pair, other) || name !== other.name || other.recheck !== recheck);
        const duplicate = pairs.some((other) => other !== pair && other.name === name);
        const project = place.kind === "project" ? projects?.find((p) => p.id === place.projectId) : undefined;
        return (
          <li key={pair.id ?? index} className={s.said}>
            <strong>{shown(name)}</strong>
            {changed && <span role="status">다른 창에서 바뀜</span>}
            <p>
              {[
                shown(toolLabel(profiles, profile)),
                valueName("model", settings.model, support),
                valueName("effort", settings.effort, undefined),
                shown(label || settings.permission || ""),
              ].join(" · ")}
            </p>
            <p>
              {place.kind === "folder"
                ? numbered(place.path)
                : "프로젝트의 새 작업 폴더 · " +
                  shown(project?.name ?? place.projectId) +
                  " · " +
                  shown(place.baseBranch)}
            </p>
            {pair.shared && <p>이 폴더에서 다른 작업이 함께 파일을 바꿀 수 있습니다</p>}
            {step && <p>{stepText[step]}</p>}
            {note && <p>{note}</p>}
            {recheck && <p role="status">{recheckText(recheck)}</p>}
            {parent && !fits(step, parent) && <p role="alert">{wider}</p>}
            {duplicate && <p role="alert">이미 쓰는 이름입니다. 다른 이름을 입력하세요.</p>}
            {pair.problem && <p role="alert">{messageText("agents.pair_invalid", { name, why: pair.problem })}</p>}
            {pair.mustConfirm && <p role="status">사용하려면 이 대상을 다시 확인하세요.</p>}
            {onEdit && onRemove && (
              <div className={s.choices}>
                {(recheck ||
                  pair.problem === "changed" ||
                  pair.problem === "settings" ||
                  pair.problem === "project" ||
                  pair.mustConfirm) && (
                  <Button size="sm" aria-label={"다시 확인 " + shown(name)} onClick={() => onEdit(index, true)}>
                    다시 확인
                  </Button>
                )}
                <Button size="sm" aria-label={"고치기 " + shown(name)} onClick={() => onEdit(index, false)}>
                  고치기
                </Button>
                <Button size="sm" aria-label={"빼기 " + shown(name)} onClick={() => onRemove(index)}>
                  빼기
                </Button>
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
