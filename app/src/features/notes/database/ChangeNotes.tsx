import { useEffect, useId, useState } from "react";
import type { Field, Row } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { CellEditor } from "./CellEditor";
import s from "./database.module.css";
import {
  belongsTo,
  canRetry,
  dropChange,
  keepInvalid,
  reconcileRow,
  repairChange,
  retryChange,
  useRowChanges,
  valueName,
} from "./rowChanges";
import type { LoadedGroup } from "./useDatabase";

export function ChangeNotes({
  fields,
  groups,
  id,
  reread,
  shown,
  verified,
  onlyRow,
}: {
  fields: Field[];
  shown: string[];
  verified: boolean;
  onlyRow?: Pick<Row, "id" | "path">;
  groups?: LoadedGroup[];
  id?: string | null;
  reread: () => Promise<unknown>;
}) {
  const prefix = useId();
  const { client, state } = useRpcSession();
  const frozen = useRowChanges((s) => s.frozen);
  const changes = useRowChanges((s) => s.changes);
  const [repair, edit] = useState<string>();
  const [all, expand] = useState(false);
  const lines = Object.entries(changes).filter(
    ([, item]) => item.database.id === id && (!onlyRow || belongsTo(item, onlyRow)) && item.state !== "sending",
  );
  useEffect(() => {
    if (!verified || !groups || state !== "ready") return;
    for (const [key, item] of Object.entries(changes)) {
      if (item.database.id === id && (!onlyRow || belongsTo(item, onlyRow)))
        void reconcileRow(client, key, item, groups, shown);
    }
  }, [verified, id, onlyRow, groups, shown, changes, client, state]);
  if (!lines.length) return null;
  const offline = state !== "ready" || frozen;
  return (
    <div aria-live="polite" className={s.changes}>
      {lines.slice(0, all ? undefined : 3).map(([key, item], index) => {
        const notice = prefix + "-" + index;
        const duplicate = lines.some(
          ([other, entry]) => other !== key && entry.title === item.title && entry.field.name === item.field.name,
        );
        const reused =
          item.row &&
          lines.some(
            ([other, entry]) => other !== key && entry.path === item.path && entry.field.key === item.field.key,
          );
        const detail =
          duplicate || reused
            ? [item.path, item.field.key, ...(reused && item.row ? [item.row] : [])]
                .map((part) => visible(part))
                .join(" · ")
            : "";
        const action = (label: string) => ({
          "aria-describedby": notice,
          "aria-label": detail ? label + " · " + detail : undefined,
        });
        const title = visible(item.title);
        const name = visible(item.field.name);
        const next = valueName(item.field, item.value);
        if (item.state === "invalid") {
          const { typed, state, value, ...change } = item;
          const draft = typed ?? "";
          const why =
            item.field.type === "number"
              ? "숫자가 아니라서"
              : item.field.type === "date"
                ? "날짜가 아니라서"
                : "1,000자를 넘어서";
          return (
            <div key={key}>
              <span>
                {title} · {name} {detail}
              </span>
              <span id={notice}>
                ‘{visible(draft)}’는 {why} 저장하지 않았습니다.
              </span>
              {repair === key ? (
                <CellEditor
                  field={item.field}
                  label={[title, name, detail].filter(Boolean).join(" · ")}
                  cell={{ value: draft, issue: null }}
                  onCancel={() => edit(undefined)}
                  onSave={(next) => {
                    edit(undefined);
                    void repairChange(client, key, next, reread);
                  }}
                  onInvalid={(typed) => {
                    edit(undefined);
                    dropChange(key);
                    keepInvalid(change, typed);
                  }}
                />
              ) : (
                <>
                  {verified && canRetry(item, fields) && (
                    <Button
                      {...action("다시 고치기")}
                      size="sm"
                      aria-disabled={offline}
                      onClick={() => {
                        if (!offline) edit(key);
                      }}
                    >
                      다시 고치기
                    </Button>
                  )}
                  <Button {...action("버리기")} size="sm" onClick={() => dropChange(key)}>
                    버리기
                  </Button>
                </>
              )}
            </div>
          );
        }
        const { current } = item;
        const checking = item.state === "checking";
        const unsure = item.state === "unsure";
        const actionable = unsure || ((verified || item.newId) && canRetry(item, fields));
        const label = item.needsRead
          ? "다시 읽기"
          : unsure
            ? "다시 확인"
            : current !== undefined
              ? `‘${next}’으로 바꾸기`
              : "다시 시도";
        const message = item.newId
          ? `‘${title}’의 새 행 ID · ${checking ? "저장됐는지 확인하는 중" : item.text}`
          : current !== undefined
            ? `‘${title}’의 ${name}가 다른 곳에서 ‘${valueName(item.field, current)}’로 바뀌었습니다.${actionable ? "" : " 바꾸려던 값은 ‘" + next + "’입니다."}`
            : checking || unsure
              ? `‘${title}’의 ${name} → ‘${next}’ · ${checking ? "저장됐는지 확인하는 중" : item.text}`
              : `‘${title}’의 ${name}를 ‘${next}’으로 바꾸지 못했습니다.${item.text && item.text !== "바꾸지 못했습니다." ? " " + item.text : ""}`;
        return (
          <div key={key}>
            <span id={notice}>
              {message} {detail}
            </span>
            {!checking && (
              <>
                {actionable && (
                  <Button
                    {...action(label)}
                    size="sm"
                    aria-disabled={offline}
                    onClick={() => {
                      if (!offline) {
                        if (item.needsRead) void reread();
                        void retryChange(client, key, reread);
                      }
                    }}
                  >
                    {label}
                  </Button>
                )}
                <Button {...action("그대로 두기")} size="sm" onClick={() => dropChange(key)}>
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
