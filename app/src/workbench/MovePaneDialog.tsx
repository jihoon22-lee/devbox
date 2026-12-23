import { useEffect, useRef } from "react";
import { Button, Dialog, Select, useToasts } from "../ui";
import { type Label, tabTitles } from "./labels";
import { type Edge, type Tab, targetsIn } from "./layout";
import { moveTo, useMoveDialog } from "./menus";
import { targetKey } from "./target";
import s from "./workbench.module.css";

const EDGES: { value: Edge; label: string }[] = [
  { value: "left", label: "왼쪽" },
  { value: "right", label: "오른쪽" },
  { value: "up", label: "위" },
  { value: "down", label: "아래" },
];

/** [칸 옮기기] and [다른 탭에 합치기]: what a drag does, by choosing. */
export function MovePaneDialog({ tabs, labels }: { tabs: Tab[]; labels: Map<string, Label> }) {
  const { open, what, to, edge } = useMoveDialog();
  const after = useRef<() => boolean>(undefined);
  const titles = tabTitles(tabs, labels);
  const own = (tab: Tab, key: string) => !!what && ("tab" in what ? tab.id === what.tab : key === what.pane);
  const panes = tabs.flatMap((tab, index) =>
    targetsIn(tab.root).map((target) => ({ tab, title: titles[index]!, key: targetKey(target) })),
  );
  const places = panes
    .filter((pane) => !own(pane.tab, pane.key))
    .map((pane) => ({ value: pane.key, label: `${pane.title} · ${labels.get(pane.key)!.title}` }));
  const chosen = places.find((place) => place.value === to)?.value ?? places[0]?.value;
  const gone = open && !panes.some((pane) => own(pane.tab, pane.key));

  useEffect(() => {
    if (!gone) return;
    useMoveDialog.setState({ open: false });
    useToasts.getState().push({ tone: "warn", title: "옮길 칸이 없어졌습니다" });
  }, [gone]);
  useEffect(() => () => useMoveDialog.setState({ open: false }), []);

  const close = () => useMoveDialog.setState({ open: false });
  return (
    <Dialog
      open={open && !gone}
      onOpenChange={(next) => !next && close()}
      title={what && "tab" in what ? "다른 탭에 합치기" : "칸 옮기기"}
      // The move waits until the dialog has let go of the focus, or the pane could not take it.
      onCloseAutoFocus={(event) => {
        const move = after.current;
        after.current = undefined;
        // A move that changes nothing leaves the focus to the dialog, which gives it back.
        if (move?.()) event.preventDefault();
      }}
      footer={
        <>
          <Button onClick={close}>취소</Button>
          <Button
            variant="primary"
            disabled={!chosen}
            onClick={() => {
              if (what && chosen) after.current = () => moveTo(what, { beside: chosen, edge });
              close();
            }}
          >
            옮기기
          </Button>
        </>
      }
    >
      <div className={s.field}>
        <span>옮길 곳</span>
        <Select
          label="옮길 곳"
          value={chosen}
          options={places}
          onValueChange={(next) => useMoveDialog.setState({ to: next })}
        />
      </div>
      <div className={s.field}>
        <span>위치</span>
        <Select
          label="위치"
          value={edge}
          options={EDGES}
          onValueChange={(next) => useMoveDialog.setState({ edge: next as Edge })}
        />
      </div>
    </Dialog>
  );
}
