import { useEffect, useState } from "react";
import type { Field } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { canRetry, dropChange, reconcileRow, retryChange, useRowChanges, valueName } from "./rowChanges";
import type { LoadedGroup } from "./useDatabase";

export function ChangeNotes({
  path,
  fields,
  groups,
  id,
  reread,
  shown,
  verified,
}: {
  path: string;
  fields: Field[];
  shown: string[];
  verified: boolean;
  groups?: LoadedGroup[];
  id?: string | null;
  reread: () => Promise<unknown>;
}) {
  const { client, state } = useRpcSession();
  const changes = useRowChanges((s) => s.changes);
  const [all, expand] = useState(false);
  const lines = Object.entries(changes).filter(([, item]) => item.database.id === id && item.state !== "sending");
  useEffect(() => {
    if (!verified || !groups || state !== "ready") return;
    for (const [key, item] of Object.entries(changes)) {
      if (item.database.id === id) void reconcileRow(client, key, item, groups, shown);
    }
  }, [verified, id, groups, shown, changes, client, state]);
  if (!lines.length) return null;
  const offline = state !== "ready";
  return (
    <div aria-live="polite" className={s.changes}>
      {lines.slice(0, all ? undefined : 3).map(([key, item]) => {
        const title = visible(item.title);
        const name = visible(item.field.name);
        const next = valueName(item.field, item.value);
        const { current } = item;
        const checking = item.state === "checking";
        const unsure = item.state === "unsure";
        const actionable = verified && (unsure || canRetry(item, fields));
        const label = unsure ? "다시 확인" : current !== undefined ? `‘${next}’으로 바꾸기` : "다시 시도";
        const message =
          current !== undefined
            ? `‘${title}’의 ${name}가 다른 곳에서 ‘${valueName(item.field, current)}’로 바뀌었습니다.${actionable ? "" : " 바꾸려던 값은 ‘" + next + "’입니다."}`
            : checking || unsure
              ? `‘${title}’의 ${name} → ‘${next}’ · ${checking ? "저장됐는지 확인하는 중" : item.text}`
              : `‘${title}’의 ${name}를 ‘${next}’으로 바꾸지 못했습니다.${item.text && item.text !== "바꾸지 못했습니다." ? " " + item.text : ""}`;
        return (
          <div key={key}>
            <span>{message}</span>
            {!checking && (
              <>
                {actionable && (
                  <Button
                    size="sm"
                    aria-disabled={offline}
                    onClick={() => {
                      if (!offline) void retryChange(client, key, reread, path);
                    }}
                  >
                    {label}
                  </Button>
                )}
                <Button size="sm" onClick={() => dropChange(key)}>
                  그대로 두기
                </Button>
              </>
            )}
          </div>
        );
      })}
      {!all && lines.length > 3 && (
        <Button size="sm" onClick={() => expand(true)}>
          외 {lines.length - 3}개
        </Button>
      )}
    </div>
  );
}
