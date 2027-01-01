import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { AttentionItem } from "../../rpc/gen/rpc";
import { useRpcMutation } from "../../rpc/query";
import { Button, Dialog, type MenuItem, useToasts } from "../../ui";
import { deferUntil } from "./inbox";

export function useInboxMenu(current?: AttentionItem) {
  const qc = useQueryClient();
  const [snapshot, capture] = useState<AttentionItem | null>();
  const [custom, select] = useState<AttentionItem>();
  const [input, edit] = useState("");
  const read = useRpcMutation("agents.mark_read");
  const snooze = useRpcMutation("agents.snooze");
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["agents.attention"] });
    void qc.invalidateQueries({ queryKey: ["agents.list"] });
  };
  const onError = () => {
    refresh();
    useToasts.getState().push({ tone: "danger", title: "처리하지 못했습니다. 현재 작업의 요청을 다시 확인하세요." });
  };
  const items: MenuItem[] = [];
  const saved = snapshot === undefined ? current : snapshot;
  const defer = ({ id, mark }: AttentionItem, untilMs: number | null) => {
    snooze.mutate({ id, mark, untilMs }, { onSuccess: refresh, onError });
  };
  if (saved) {
    const { id, mark, kind, unread, untilMs } = saved;
    const disabled = mark !== current?.mark || read.isPending || snooze.isPending;
    if (unread && (kind === "result" || kind === "failed"))
      items.push({
        label: kind === "result" ? "결과 읽음" : "실패 확인",
        disabled,
        onSelect: () => read.mutate({ id, mark }, { onSuccess: refresh, onError }),
      });
    if (untilMs) items.push({ label: "미루기 해제", disabled, onSelect: () => defer(saved, null) });
    for (const [value, label] of [
      ["30m", "30분 미루기"],
      ["2h", "2시간 미루기"],
      ["tomorrow", "내일 오전 9시까지 미루기"],
    ] as const) {
      items.push({ label, disabled, onSelect: () => defer(saved, deferUntil(value, Date.now())!) });
    }
    items.push({
      label: "미룰 시각 지정…",
      disabled,
      afterClose: true,
      onSelect: () => {
        edit("");
        select(saved);
      },
    });
  }
  const valid = custom && current?.mark === custom.mark;
  const dialog = custom && (
    <Dialog
      open
      onOpenChange={() => select(undefined)}
      title="작업 미루기"
      description="새 질문이나 승인 요청, 실패가 생기면 바로 표시합니다."
      footer={
        <>
          <Button onClick={() => select(undefined)}>취소</Button>
          <Button
            disabled={!valid || !deferUntil("custom", Date.now(), input)}
            onClick={() => {
              const until = deferUntil("custom", Date.now(), input);
              if (valid && until) {
                defer(custom, until);
                select(undefined);
              }
            }}
          >
            미루기
          </Button>
        </>
      }
    >
      <label>
        다시 표시할 시각 <input type="datetime-local" value={input} onChange={(e) => edit(e.currentTarget.value)} />
      </label>
      {!valid && <p role="alert">요청이 바뀌었습니다. 작업을 다시 확인하세요.</p>}
      {valid && input && !deferUntil("custom", Date.now(), input) && <p role="alert">현재보다 늦은 시각을 정하세요.</p>}
    </Dialog>
  );
  return { items, dialog, onOpenChange: (open: boolean) => capture(open ? (current ?? null) : undefined) };
}
