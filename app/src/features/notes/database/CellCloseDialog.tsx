import { ConfirmDialog } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { dropChange, useRowChanges, valueName } from "./rowChanges";

/** Mounted outside the connection gate. The tab or even the database may be gone. */
export function CellCloseDialog() {
  const blocked = useRowChanges((s) => s.blocked);
  const current = useRowChanges((s) => s.blocked && s.changes[s.blocked.key]);
  if (!blocked || current !== blocked.item) return null;
  const { key, item, disconnected } = blocked;
  const close = () => useRowChanges.setState({ blocked: undefined });
  const draft = item.typed === undefined ? valueName(item.field, item.value) : visible(item.typed);
  const place = [item.database.path, item.path, item.title, item.field.name].map(visible).join(" · ");
  return (
    <ConfirmDialog
      open
      title={disconnected ? "연결이 끊겨 닫지 않았습니다." : "저장하지 않은 값이 있습니다."}
      body={place + "\n" + draft}
      confirmLabel="버리기"
      onCancel={close}
      onConfirm={() => {
        if (useRowChanges.getState().changes[key] === item) dropChange(key);
        close();
      }}
    >
      <p>
        {item.text ?? (item.current !== undefined ? "다른 곳에서 이 값을 먼저 바꿨습니다." : "값을 확인해 주세요.")}
      </p>
      <p>버리면 이 창에 남은 값만 없어집니다. 노트는 바뀌지 않습니다.</p>
    </ConfirmDialog>
  );
}
