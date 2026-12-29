import {
  defaultRangeExtractor,
  observeElementOffset,
  observeElementRect,
  type Rect,
  useVirtualizer,
} from "@tanstack/react-virtual";
import { type KeyboardEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { Cell, CellValue, Field, FieldType, Row, ShownDatabase } from "../../../rpc/gen/rpc";
import { useKeptRef } from "../../../workbench/kept";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { CellEditor } from "./CellEditor";
import { CellText, Issue, webAddress } from "./CellText";
import { sameValue } from "./cellInput";
import s from "./database.module.css";
import { IssueMenu } from "./IssueMenu";
import { useNewTitle } from "./newTitle";
import { cellKey, changeFor, changeValue, forgetConfirmed, keepInvalid, useRowChanges } from "./rowChanges";
import { beginRow, type RowEvidence, watchRow } from "./rowEvidence";
import { rowReason, shortTitle } from "./texts";
import { type LoadedGroup, rowKey } from "./useDatabase";

const HEIGHT = 32;
const width: Record<FieldType, number> = {
  text: 200,
  url: 200,
  multi: 200,
  select: 140,
  status: 140,
  date: 120,
  number: 120,
  checkbox: 80,
};
interface Selection {
  id: string;
  index: number;
  key: string;
}
interface Editing {
  client: RpcClient;
  database: ShownDatabase;
  offline: boolean;
  evidence?: RowEvidence;
  hold(on: boolean): void;
  reread(): Promise<unknown>;
}
interface Session {
  cell: Cell | undefined;
  index: number;
  key: string;
  mode: "issue" | "edit" | "empty";
  edit: Editing;
}
interface Props {
  edit?: Editing;
  view: string;
  fields: Field[];
  groups: LoadedGroup[];
  more(option: string | null): void;
  onOpen(path: string): void;
}

// The sticky header and title have already been accounted for inside the grid.
// Its focused row can still be clipped by the editor or the reading pane.
function revealInNote(cell: HTMLElement) {
  if (cell.ownerDocument.activeElement !== cell) return;
  const note = cell.closest<HTMLElement>(".cm-scroller") ?? cell.closest('[data-preview=""]')?.parentElement;
  if (!note?.clientHeight) return;
  const zoom = note.currentCSSZoom || 1;
  const top = note.getBoundingClientRect().top + note.clientTop * zoom;
  const bottom = top + note.clientHeight * zoom;
  const rect = cell.getBoundingClientRect();
  if (!rect.height) return;
  if (rect.top < top) note.scrollTop += Math.floor((rect.top - top) / zoom);
  else if (rect.bottom > bottom) note.scrollTop += Math.ceil((rect.bottom - bottom) / zoom);
}

export function TableView({ view, fields, groups, more, onOpen, edit }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const saved = useKeptRef("db-scroll:" + view, { top: 0, left: 0 });
  const viewport = useKeptRef("db-viewport:" + view, { height: 320, width: 640 });
  const reportRect = useRef<(rect: Rect) => void>(undefined);
  const reportOffset = useRef<(top: number, moving: boolean) => void>(undefined);
  const afterSize = useRef<() => void>(undefined);
  const rows = useMemo(() => groups.flatMap((group) => group.rows), [groups]);
  const stamps = useMemo(() => groups.flatMap((group) => group.readAt ?? group.rows.map(() => 0)), [groups]);
  const count = groups.reduce((sum, g) => sum + g.count, 0);
  const columns = useMemo(() => [undefined, ...fields], [fields]);
  const [picked, pick] = useState<Selection>();
  useNewTitle(rows, pick, root);
  const focus = useRef<HTMLElement | null>(null);
  const end = useRef(false);
  const [session, setSession] = useState<Session>();
  const lock = session?.edit;
  useLayoutEffect(() => {
    if (!lock) return;
    const unwatch = lock.evidence && watchRow(lock.evidence);
    lock.hold(true);
    return () => {
      unwatch?.();
      lock.hold(false);
    };
  }, [lock]);
  const found = picked ? rows.findIndex((row) => rowKey(row) === picked.id) : -1;
  const index = found < 0 ? Math.min(picked?.index ?? 0, rows.length - 1) : found;
  const col = Math.max(
    0,
    columns.findIndex((field) => (field?.key ?? "title") === picked?.key),
  );
  // The previous position is not a substitute while the ID could be on a later page.
  const unresolved = !!picked && found < 0 && groups.some((group) => group.more);
  const current = unresolved ? undefined : rows[index];
  const id = current && rowKey(current);
  const key = columns[col]?.key ?? "title";
  // Remember the last actual place as well as the identity, even before the first key press.
  if (id !== undefined && (picked?.id !== id || picked.index !== index || picked.key !== key)) pick({ id, index, key });

  const virtual = useVirtualizer({
    count: rows.length,
    getScrollElement: () => root.current,
    estimateSize: () => HEIGHT,
    useFlushSync: false,
    paddingStart: HEIGHT,
    overscan: 4,
    // Draw the rows at the saved position before the browser reports the restored scroll.
    // A shorter answer may have arrived while the pane was hidden. Include the sticky header.
    initialRect: viewport.current,
    initialOffset: () => Math.max(0, Math.min(saved.current.top, (rows.length + 1) * HEIGHT - viewport.current.height)),
    observeElementRect: (instance, notify) => {
      reportRect.current = (rect) => {
        if (rect.height > 0) {
          viewport.current = rect;
          afterSize.current?.();
        }
        notify(rect);
      };
      return observeElementRect(instance, reportRect.current);
    },
    observeElementOffset: (instance, notify) => {
      reportOffset.current = notify;
      return observeElementOffset(instance, notify);
    },
    rangeExtractor: (range) => {
      const items = defaultRangeExtractor(range);
      for (const i of [index, session?.index]) {
        if (i !== undefined && i >= 0 && i < rows.length && !items.includes(i)) items.push(i);
      }
      return items.sort((a, b) => a - b);
    },
  });
  const windowRows = virtual.getVirtualItems();
  const last = virtual.range?.endIndex ?? 0;
  useEffect(() => {
    let through = 0;
    for (const group of groups) {
      through += group.rows.length;
      if (group.more && (unresolved || end.current || last >= through - 20)) {
        more(group.option);
        return;
      }
    }
    if (end.current && rows.length) {
      end.current = false;
      const final = rows.length - 1;
      pick({ id: rowKey(rows[final]!), index: final, key: columns.at(-1)?.key ?? "title" });
    }
  }, [groups, rows, last, more, columns, unresolved]);

  useLayoutEffect(() => {
    const box = root.current!;
    const host = box.closest("[data-database-host]");
    // A taller grid can clamp the saved top to zero without firing a scroll event.
    const readOffset = () => {
      if (!box.isConnected) return;
      afterSize.current = undefined;
      const top = box.scrollTop;
      if (top !== virtual.scrollOffset) reportOffset.current?.(top, false);
    };
    const restore = () => {
      box.scrollTop = saved.current.top;
      box.scrollLeft = saved.current.left;
      const height = box.isConnected ? box.clientHeight : 0;
      if (!height) {
        // Placement can precede layout. Read the first measured position without scrolling again.
        afterSize.current = readOffset;
        return;
      }
      readOffset();
      if (height !== virtual.scrollRect?.height) reportRect.current?.({ height, width: box.clientWidth });
    };
    restore();
    host?.addEventListener("db-placed", restore);
    return () => {
      afterSize.current = undefined;
      host?.removeEventListener("db-placed", restore);
    };
  }, [saved, virtual]);
  // A refreshed cell can lose its focused button without changing either coordinate.
  useLayoutEffect(() => {
    const box = root.current!;
    if (!focus.current || session) return;
    const active = document.activeElement;
    if (active !== document.body && !box.contains(active)) return;
    if (active === document.body && focus.current.isConnected) return;
    const target = unresolved ? box : box.querySelector<HTMLElement>('[aria-selected="true"]');
    if (target && !target.contains(active)) target.focus({ preventScroll: true });
  });
  useLayoutEffect(() => {
    const box = root.current!;
    const cell = box.querySelector<HTMLElement>('[aria-selected="true"]');
    if (id === undefined || !focus.current || !cell) return;
    const top = index * HEIGHT;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (top + 2 * HEIGHT > box.scrollTop + box.clientHeight) box.scrollTop = top + 2 * HEIGHT - box.clientHeight;
    if (col === 0) box.scrollLeft = 0;
    else if (cell.offsetLeft < box.scrollLeft + 260) box.scrollLeft = cell.offsetLeft - 260;
    else if (cell.offsetLeft + cell.offsetWidth > box.scrollLeft + box.clientWidth)
      box.scrollLeft = cell.offsetLeft + cell.offsetWidth - box.clientWidth;
    revealInNote(cell);
  }, [index, col, id]);

  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (
      !event.currentTarget.contains(event.target as Node) ||
      event.nativeEvent.isComposing ||
      event.keyCode === 229 ||
      !rows.length
    )
      return;
    if (unresolved && event.key === "Enter") {
      event.preventDefault();
      return;
    }
    const page = Math.max(1, Math.floor(event.currentTarget.clientHeight / HEIGHT) - 1);
    let i = index,
      c = col;
    end.current = false;
    switch (event.key) {
      case "ArrowUp":
        i--;
        break;
      case "ArrowDown":
        i++;
        break;
      case "ArrowLeft":
        c--;
        break;
      case "ArrowRight":
        c++;
        break;
      case "PageDown":
        i += page;
        break;
      case "PageUp":
        i -= page;
        break;
      case "Home":
        c = 0;
        if (event.ctrlKey) i = 0;
        break;
      case "End":
        c = fields.length;
        if (event.ctrlKey) {
          i = rows.length - 1;
          end.current = groups.some((group) => group.more);
        }
        break;
      default:
        return;
    }
    event.preventDefault();
    i = Math.min(rows.length - 1, Math.max(0, i));
    c = Math.min(fields.length, Math.max(0, c));
    pick({ id: rowKey(rows[i]!), index: i, key: columns[c]?.key ?? "title" });
  };
  const tracks = columns.map((field) => (field ? width[field.type] : 260) + "px").join(" ");
  return (
    <div
      ref={root}
      role="grid"
      aria-label="데이터베이스의 표"
      aria-readonly={!edit || edit.offline}
      aria-rowcount={count + 1}
      aria-colcount={columns.length}
      className={s.grid}
      tabIndex={unresolved ? 0 : undefined}
      onKeyDown={move}
      onFocus={(e) => {
        focus.current = e.target;
      }}
      onBlur={(e) => {
        const box = e.currentTarget;
        const leave = () => {
          if (box.contains(document.activeElement)) return;
          focus.current = null;
          end.current = false;
        };
        if (!e.relatedTarget) queueMicrotask(leave);
        else if (!box.contains(e.relatedTarget)) {
          focus.current = null;
          end.current = false;
        }
      }}
      onScroll={(e) => {
        const node = e.currentTarget;
        if (node.isConnected) saved.current = { top: node.scrollTop, left: node.scrollLeft };
      }}
    >
      <div className={s.sheet} style={{ height: virtual.getTotalSize() }}>
        <div role="row" aria-rowindex={1} className={s.header} style={{ gridTemplateColumns: tracks }}>
          {columns.map((field) => {
            const name = field ? visible(field.name) : "제목";
            return (
              <div key={field?.key ?? "title"} role="columnheader" title={shortTitle(name)}>
                {name}
              </div>
            );
          })}
        </div>
        {windowRows.map((item) => {
          const row = rows[item.index]!;
          const identity = rowKey(row);
          return (
            <div
              role="row"
              aria-rowindex={item.index + 2}
              key={identity}
              className={s.row}
              style={{ top: item.start, gridTemplateColumns: tracks }}
            >
              {columns.map((field, n) => {
                const selected = !unresolved && item.index === index && n === col;
                const name = field?.key ?? "title";
                return (
                  <GridCell
                    key={name}
                    row={row}
                    stamp={stamps[item.index] ?? 0}
                    field={field}
                    column={n}
                    view={view}
                    selected={selected}
                    edit={edit}
                    session={session?.index === item.index && session.key === name ? session : undefined}
                    begin={(mode, active, cell) => {
                      const evidence = active.evidence ?? beginRow(active.database.id, row);
                      setSession({ index: item.index, key: name, mode, cell, edit: { ...active, evidence } });
                    }}
                    select={() => {
                      if (!selected) pick({ id: identity, index: item.index, key: name });
                    }}
                    finish={(then) => {
                      setSession(undefined);
                      const next = Math.max(
                        0,
                        Math.min(fields.length, n + (then === "next" ? 1 : then === "previous" ? -1 : 0)),
                      );
                      pick({ id: identity, index: item.index, key: columns[next]?.key ?? "title" });
                      if (document.activeElement instanceof HTMLElement) focus.current = document.activeElement;
                    }}
                    onOpen={onOpen}
                  />
                );
              })}
            </div>
          );
        })}
      </div>
    </div>
  );
}

const idField: Field = { type: "text", name: "행 ID", key: "devbox-row" };
interface GridCellProps {
  stamp: number;
  row: Row;
  view: string;
  field?: Field;
  column: number;
  selected: boolean;
  edit?: Editing;
  session?: Session;
  begin(mode: Session["mode"], active: Editing, cell: Cell | undefined): void;
  select(): void;
  finish(then: "stay" | "next" | "previous"): void;
  onOpen(path: string): void;
}
function GridCell({
  row,
  stamp,
  view,
  field,
  column,
  selected,
  edit,
  session,
  select,
  begin,
  finish,
  onOpen,
}: GridCellProps) {
  const active = session?.edit ?? edit;
  const title = visible(row.title || row.path.split("/").at(-1) || row.path);
  const identity = cellKey(edit?.database.id ?? "", row.id, row.path, field?.key ?? "title");
  const confirmed = useRowChanges((state) => state.confirmed[identity]);
  const frozen = useRowChanges((state) => state.frozen);
  useEffect(() => {
    if (confirmed && stamp > confirmed.at) forgetConfirmed(identity, stamp);
  }, [identity, stamp, confirmed]);
  const current =
    confirmed && stamp <= confirmed.at
      ? { value: confirmed.value, issue: null }
      : field && Object.hasOwn(row.cells, field.key)
        ? row.cells[field.key]
        : undefined;
  // A different grid may retire a confirmation while this input still shows it.
  const cell = session ? session.cell : current;
  const was = cell?.value ?? null;
  const key = row.problem ? idField.key : (field?.key ?? "title");
  const pending = useRowChanges((state) => edit && changeFor(state.changes, edit.database.id, row, key));
  const sending = pending?.state === "sending" || pending?.state === "checking";
  const locked = frozen || !!pending || !!edit?.offline;
  const issue = !!(row.problem || cell?.issue);
  const change = active && {
    database: active.database,
    evidence: active.evidence ?? beginRow(active.database.id, row),
    view,
    path: row.path,
    row: row.id,
    title: row.title,
    field: field ?? idField,
    was,
  };
  function save(value: CellValue | null, then: "stay" | "next" | "previous" = "stay") {
    if (session) finish(then);
    if (!active || !change || sameValue(was, value)) return;
    void changeValue(active.client, { ...change, value }, active.reread);
  }
  function start() {
    if (session || useRowChanges.getState().frozen) return;
    if (issue && active) {
      begin("issue", active, cell);
      return;
    }
    if (!field) {
      onOpen(row.path);
      return;
    }
    if (locked || !active) return;
    if (field.type === "checkbox") save(was === "true" ? "false" : "true");
    else begin("edit", active, cell);
  }
  const shown = sending && !pending.newId ? { value: pending.value, issue: null } : cell;
  const web = field && webAddress(field, shown);
  return (
    <div
      role="gridcell"
      aria-keyshortcuts={web ? "Control+Enter" : undefined}
      aria-colindex={column + 1}
      aria-selected={selected}
      aria-disabled={locked || undefined}
      tabIndex={selected && !session ? 0 : -1}
      data-editing={session?.mode === "edit" || session?.mode === "empty" || undefined}
      onFocus={select}
      onClick={(event) => {
        if (
          session ||
          !event.currentTarget.contains(event.target as Node) ||
          (event.target as HTMLElement).closest("button")
        )
          return;
        event.currentTarget.focus({ preventScroll: true });
        if (event.detail <= 1 && (issue || field?.type === "checkbox")) start();
      }}
      onDoubleClick={(event) => {
        if (session || issue || field?.type === "checkbox" || (event.target as HTMLElement).closest("button")) return;
        event.currentTarget.focus({ preventScroll: true });
        start();
      }}
      onKeyDown={(event) => {
        if (session || event.nativeEvent.isComposing || event.keyCode === 229 || event.target !== event.currentTarget)
          return;
        if (event.key === "Enter" || event.key === "F2" || (event.key === " " && field?.type === "checkbox")) {
          event.preventDefault();
          event.stopPropagation();
          if (event.repeat) return;
          if (web && event.ctrlKey && event.key === "Enter")
            event.currentTarget.querySelector<HTMLButtonElement>("[data-open-web]")?.click();
          else start();
        } else if (field && (event.key === "Delete" || event.key === "Backspace")) {
          event.preventDefault();
          event.stopPropagation();
          if (!event.repeat && !locked && !issue) save(null);
        }
      }}
    >
      {session && active && change ? (
        session.mode === "issue" ? (
          <IssueMenu
            client={active.client}
            field={field}
            cell={cell}
            row={row}
            offline={locked}
            onOpen={onOpen}
            onClose={() => finish("stay")}
            onEdit={(empty) => begin(empty ? "empty" : "edit", active, cell)}
            onFix={save}
            onNewId={() => {
              finish("stay");
              void changeValue(
                active.client,
                { ...change, field: idField, was: null, value: null, newId: true },
                active.reread,
              );
            }}
          />
        ) : (
          field && (
            <CellEditor
              field={field}
              replacement={session.mode === "empty"}
              cell={session.mode === "empty" ? undefined : cell}
              label={title + " · " + visible(field.name)}
              onUnchanged={finish}
              onSave={save}
              onCancel={() => finish("stay")}
              onInvalid={(typed) => {
                finish("stay");
                keepInvalid(change, typed);
              }}
            />
          )
        )
      ) : field?.type === "checkbox" && edit && !shown?.issue ? (
        <span
          role="checkbox"
          aria-label={visible(field.name)}
          aria-checked={shown?.value == null ? "mixed" : shown.value === "true"}
          aria-disabled={locked || !!row.problem}
          className={s.check}
        >
          {shown?.value == null ? "−" : shown.value === "true" ? "✓" : ""}
        </span>
      ) : field ? (
        <CellText field={field} cell={shown} />
      ) : (
        <>
          <button
            type="button"
            tabIndex={-1}
            className={s.cut}
            title={shortTitle(title)}
            onClick={() => onOpen(row.path)}
          >
            {title}
          </button>
          {row.problem && <Issue reason={rowReason(row.problem, row.path)} />}
        </>
      )}
      {sending && <span className={s.saving}>저장하는 중</span>}
    </div>
  );
}
