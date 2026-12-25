import type { DatabaseView, View } from "../../../rpc/gen/rpc";
import { Tabs } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";

export function ViewTabs({ answer, view, onSelect }: { answer: DatabaseView; view: View; onSelect(id: string): void }) {
  const items = answer.definition!.views.map(({ id, name }) => ({ id, label: visible(name) }));
  const count = view.filters.length ? `${answer.total}개 중 ${answer.count}개` : `${answer.count}개`;
  return (
    <Tabs
      label="보기"
      items={items}
      active={view.id}
      onSelect={onSelect}
      actions={<span className={s.count}>{count}</span>}
    />
  );
}
