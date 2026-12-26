import { useQueryClient } from "@tanstack/react-query";
import type { RpcError } from "../../../rpc/client";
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
  refusal,
  current,
  parent,
}: {
  pairs: PairDraft[];
  profiles: ToolProfile[];
  onEdit?: (index: number, recheck: boolean) => void;
  onRemove?: (index: number) => void;
  refusal?: RpcError;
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
        const detail = refusal?.detail as { name?: string; why?: string } | undefined;
        const error = refusal?.code === "agents.pair_invalid" && detail?.name === name;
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
            {error && <p role="alert">{messageText(refusal.code, refusal.detail)}</p>}
            {onEdit && onRemove && (
              <div className={s.choices}>
                {(recheck || (error && detail?.why === "changed")) && (
                  <Button size="sm" onClick={() => onEdit(index, true)}>
                    다시 확인
                  </Button>
                )}
                <Button size="sm" onClick={() => onEdit(index, false)}>
                  고치기
                </Button>
                <Button size="sm" onClick={() => onRemove(index)}>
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
