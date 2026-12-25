import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";
import { type KeyboardEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Field, FieldType } from "../../../rpc/gen/rpc";
import { useKeptRef } from "../../../workbench/kept";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { CellText, Issue } from "./CellText";
import s from "./database.module.css";
import { useNewTitle } from "./newTitle";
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
interface Props {
  view: string;
  fields: Field[];
  groups: LoadedGroup[];
  more(option: string | null): void;
  onOpen(path: string): void;
}

export function TableView({ view, fields, groups, more, onOpen }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const saved = useKeptRef("db-scroll:" + view, { top: 0, left: 0 });
  const rows = useMemo(() => groups.flatMap((group) => group.rows), [groups]);
  const count = groups.reduce((sum, g) => sum + g.count, 0);
  const columns = useMemo(() => [undefined, ...fields], [fields]);
  const [picked, pick] = useState<Selection>();
  useNewTitle(rows, pick, root);
  const focus = useRef<HTMLElement | null>(null);
  const end = useRef(false);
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
    initialRect: { height: 320, width: 640 },
    rangeExtractor: (range) => {
      const items = defaultRangeExtractor(range);
      if (index >= 0 && !items.includes(index)) {
        if (index < range.startIndex) items.unshift(index);
        else items.push(index);
      }
      return items;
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
    const restore = () => {
      box.scrollTop = saved.current.top;
      box.scrollLeft = saved.current.left;
    };
    restore();
    host?.addEventListener("db-placed", restore);
    return () => host?.removeEventListener("db-placed", restore);
  }, [saved]);
  // A refreshed cell can lose its focused button without changing either coordinate.
  useLayoutEffect(() => {
    const box = root.current!;
    if (!focus.current) return;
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
      case "Enter": {
        if (event.target instanceof HTMLButtonElement) return;
        const button = (event.target as HTMLElement).querySelector("button");
        if (button) {
          event.preventDefault();
          button.click();
        }
        return;
      }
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
      aria-readonly="true"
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
          const title = visible(row.title || row.path.split("/").at(-1) || row.path);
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
                  <div
                    role="gridcell"
                    key={name}
                    aria-colindex={n + 1}
                    aria-selected={selected}
                    tabIndex={selected ? 0 : -1}
                    onFocus={() => {
                      if (!selected) pick({ id: identity, index: item.index, key: name });
                    }}
                  >
                    {field ? (
                      <CellText
                        field={field}
                        cell={Object.hasOwn(row.cells, field.key) ? row.cells[field.key] : undefined}
                      />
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
                  </div>
                );
              })}
            </div>
          );
        })}
      </div>
    </div>
  );
}
