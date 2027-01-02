import { useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { shown } from "../chat/unseen";
import s from "./Context.module.css";
import { CollectButton } from "./ContextButton";
import { definitionText, projectParams } from "./model";
import { capture } from "./sources";

export function AddDefinition({ projectId }: { projectId: string | null }) {
  const client = useRpc();
  const [open, setOpen] = useState(false);
  const [name, pick] = useState("");
  const list = useRpcQuery("runtime.list", projectParams(projectId ?? undefined), { enabled: open, staleTime: 0 });
  const defs = list.data?.defs.filter((row) => row.def.kind !== "schedule") ?? [];
  const selected = defs.find((d) => d.def.id === name);
  return (
    <div>
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
        실행 정의에서 담기
      </Button>
      {open && (
        <div className={s.line}>
          <label>
            {projectId ? "프로젝트 실행 정의" : "개인 실행 정의"}
            <select value={name} onChange={(e) => pick(e.target.value)}>
              <option value="">선택하세요</option>
              {defs.map(({ def }) => (
                <option value={def.id} key={def.id}>
                  {shown(def.id)}
                </option>
              ))}
            </select>
          </label>
          {list.error && <p role="alert">실행 정의를 확인하지 못했습니다.</p>}
          {selected && (
            <CollectButton
              disabled={list.isFetching || !!list.error}
              read={() =>
                capture(client, {
                  kind: "definition",
                  projectId: projectId ?? undefined,
                  target: name,
                  start: 1,
                  end: 1,
                  excerpt: definitionText(selected),
                })
              }
            />
          )}
        </div>
      )}
    </div>
  );
}
