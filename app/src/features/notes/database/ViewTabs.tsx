import type { DatabaseView, View } from "../../../rpc/gen/rpc";
import { Tabs } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";

export function ViewTabs({
  views,
  active,
  answer,
  onSelect,
}: {
  views: View[];
  active?: string;
  answer?: DatabaseView;
  onSelect(id: string): void;
}) {
  const items = views.map(({ id, name }) => ({ id, label: visible(name) }));
  const filtered = views.find((view) => view.id === active)?.filters.length;
  const count = answer && (filtered ? `${answer.total}개 중 ${answer.count}개` : `${answer.count}개`);
  return (
    <Tabs
      label="보기"
      items={items}
      active={active}
      onSelect={onSelect}
      actions={count && <span className={s.count}>{count}</span>}
    />
  );
}
