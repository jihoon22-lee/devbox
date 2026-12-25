import { useState } from "react";
import type { DatabaseChange, DatabaseView, View, ViewType } from "../../../rpc/gen/rpc";
import { Button, Menu, Tabs } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { FieldsDialog } from "./FieldsDialog";
import { editableDefinition } from "./ProblemPage";
import { groupsFor, ViewDialog } from "./ViewDialog";

type Action = { type: "fields" } | { type: ViewType; view?: View; remove?: boolean };
export function ViewTabs({
  views,
  active,
  answer,
  onSelect,
  hold,
  reload,
}: {
  views: View[];
  active?: string;
  answer?: DatabaseView;
  onSelect(id: string | undefined): void;
  hold(on: boolean): void;
  reload(): Promise<unknown>;
}) {
  const [dialog, show] = useState<Action>();
  const definition = editableDefinition(answer);
  const board = groupsFor(definition?.fields ?? []).length > 0;
  const filtered = views.find((v) => v.id === active)?.filters.length;
  const count = answer && (filtered ? `${answer.total}개 중 ${answer.count}개` : `${answer.count}개`);
  function open(action: Action) {
    hold(true);
    show(action);
  }
  function close(saved?: DatabaseChange) {
    show(undefined);
    hold(false);
    if (!saved) return;
    if (saved.kind === "add_view") onSelect(saved.view.id);
    else if (saved.kind === "remove_view" && saved.id === active) onSelect(views.find((v) => v.id !== active)?.id);
    void reload();
  }
  const items = views.map((view) => ({
    id: view.id,
    label: visible(view.name),
    action: definition && (
      <Menu
        trigger={
          <button type="button" aria-label={visible(view.name) + " 메뉴"}>
            ⋯
          </button>
        }
        items={[
          { label: "보기 설정…", afterClose: true, onSelect: () => open({ type: view.type, view }) },
          {
            label: "보기 삭제",
            danger: true,
            afterClose: true,
            onSelect: () => open({ type: view.type, view, remove: true }),
          },
        ]}
      />
    ),
  }));
  const actions = definition && (
    <>
      <Menu
        label="보기 추가"
        trigger={
          <Button size="sm" aria-label="보기 추가">
            {views.length ? "+" : "보기 추가"}
          </Button>
        }
        items={[
          { label: "표", disabled: views.length >= 32, afterClose: true, onSelect: () => open({ type: "table" }) },
          {
            label: "보드",
            description: board ? undefined : "상태나 선택 속성이 있어야 합니다.",
            disabled: !board || views.length >= 32,
            afterClose: true,
            onSelect: () => open({ type: "board" }),
          },
        ]}
      />
      <Button size="sm" onClick={() => open({ type: "fields" })}>
        속성…
      </Button>
    </>
  );
  const settings = definition && answer && { path: answer.path, definition, onClose: close };
  return (
    <>
      {items.length ? (
        <Tabs
          label="보기"
          items={items}
          active={active}
          onSelect={onSelect}
          actions={
            <>
              {count && <span className={s.count}>{count}</span>}
              {actions}
            </>
          }
        />
      ) : (
        <div className={s.setting}>
          <span>보기가 없습니다.</span>
          {actions}
        </div>
      )}
      {settings &&
        dialog &&
        (dialog.type === "fields" ? (
          <FieldsDialog {...settings} active={answer?.view ?? null} />
        ) : (
          <ViewDialog {...settings} {...dialog} />
        ))}
    </>
  );
}
