import { type PointerEvent, useRef, useState } from "react";
import type { Field, Row } from "../../../rpc/gen/rpc";
import { Menu } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { CellText } from "./CellText";
import s from "./database.module.css";
import { changeFor, useRowChanges, valueName } from "./rowChanges";
import { cellReason, rowReason, shortTitle } from "./texts";

export const titleOf = (row: Row) => visible(row.title || row.path.split("/").at(-1) || row.path);
export const cellOf = (row: Row, field: Field) =>
  Object.hasOwn(row.cells, field.key) ? row.cells[field.key] : undefined;

interface Content {
  row: Row;
  fields: Field[];
}
export function CardText({ row, fields }: Content) {
  return (
    <>
      <span className={s.cut} title={shortTitle(titleOf(row))}>
        {titleOf(row)}
      </span>
      {fields.map((field) => {
        const cell = cellOf(row, field);
        return (
          <span className={s.cardLine} key={field.key}>
            <span className={s.hidden}>{visible(field.name)}</span>
            {cell?.value == null && !cell?.issue ? (
              "–"
            ) : field.type === "url" && !cell?.issue ? (
              <span className={s.cut}>{valueName(field, cell?.value ?? null)}</span>
            ) : (
              <CellText field={field} cell={cell} />
            )}
          </span>
        );
      })}
    </>
  );
}

interface Props extends Content {
  database: string;
  field: Field;
  top: number;
  height: number;
  selected: boolean;
  offline: boolean;
  onFocus(): void;
  onPress(event: PointerEvent<HTMLButtonElement>): void;
  onOpen(): void;
  onMove(at: DOMRect): void;
  onFix(value: string): void;
}

export function BoardCard({
  database,
  row,
  fields,
  field,
  selected,
  top,
  height,
  offline,
  onFocus,
  onPress,
  onOpen,
  onMove,
  onFix,
}: Props) {
  const button = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState(false);
  const change = useRowChanges((state) => changeFor(state.changes, database, row, field.key));
  const cell = cellOf(row, field);
  const issue = cell?.issue;
  const unknown = issue?.kind === "unknown" ? issue : undefined;
  const suggestion = unknown?.suggest;
  const busy = change?.state === "sending" || change?.state === "checking";
  const reason = row.problem
    ? rowReason(row.problem, row.path)
    : issue?.kind === "unread"
      ? cellReason(issue, field.type)
      : change?.state === "checking"
        ? "저장됐는지 확인하는 중"
        : busy
          ? `‘${valueName(field, change.value)}’로 옮기는 중`
          : change
            ? "위에서 바꾸지 못한 값을 확인해 주세요."
            : undefined;
  const locked = offline || !!reason;
  const focus = () => button.current?.focus({ preventScroll: true });
  return (
    <div className={s.card} style={{ top, height }} data-board-card="">
      <button
        type="button"
        aria-label={titleOf(row)}
        tabIndex={selected ? 0 : -1}
        className={s.cardButton}
        ref={button}
        aria-disabled={busy || undefined}
        onFocus={onFocus}
        onPointerDown={(event) => {
          if (event.button === 0 && !locked) onPress(event);
        }}
        onClick={() => {
          if (!busy) onOpen();
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
            event.preventDefault();
            event.stopPropagation();
            setMenu(true);
          } else if (event.key === "Enter") {
            event.preventDefault();
            if (!busy) onOpen();
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          focus();
          setMenu(true);
        }}
      />
      <CardText row={row} fields={fields} />
      <div className={s.cardLine}>
        {reason ? (
          <span className={s.cut} title={shortTitle(reason)}>
            {reason}
          </span>
        ) : (
          unknown && (
            <>
              <span className={s.cut}>{`확인 필요 · ${visible(unknown.items.join(", "))}`}</span>
              {suggestion && (
                <button
                  tabIndex={-1}
                  type="button"
                  aria-disabled={locked}
                  onClick={() => {
                    if (!locked) {
                      focus();
                      onFix(suggestion);
                    }
                  }}
                >
                  ‘{valueName(field, suggestion)}’으로 고치기
                </button>
              )}
            </>
          )
        )}
      </div>
      <Menu
        label="카드 메뉴"
        open={menu}
        onOpenChange={setMenu}
        onCloseFocus={focus}
        trigger={
          <button type="button" tabIndex={-1} className={s.cardMenu} aria-label="카드 메뉴" title={reason}>
            ⋯
          </button>
        }
        items={[
          { label: "노트 열기", onSelect: onOpen, disabled: busy, afterClose: true },
          {
            label: "다른 열로 이동…",
            disabled: locked,
            onSelect: () => {
              if (button.current) onMove(button.current.getBoundingClientRect());
            },
            afterClose: true,
          },
          ...(suggestion
            ? [
                {
                  label: `‘${valueName(field, suggestion)}’으로 고치기`,
                  disabled: locked,
                  onSelect: () => onFix(suggestion),
                },
              ]
            : []),
        ]}
      />
    </div>
  );
}
