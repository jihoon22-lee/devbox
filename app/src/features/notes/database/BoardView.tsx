import {
  type KeyboardEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type { Field, Row, ShownDatabase } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { useKeptRef } from "../../../workbench/kept";
import { followPress } from "../../../workbench/press";
import { BoardCard, CardText, cellOf, titleOf } from "./BoardCard";
import s from "./database.module.css";
import { OptionList } from "./OptionList";
import { changeValue, valueName } from "./rowChanges";
import { type LoadedGroup, rowKey } from "./useDatabase";

const WIDTH = 264;
const HEAD = 36;
interface Props {
  view: string;
  database: ShownDatabase;
  field: Field;
  fields: Field[];
  groups: LoadedGroup[];
  more(option: string | null): void;
  onOpen(path: string): void;
  reread(): Promise<unknown>;
}
type Option = string | null;
interface Held {
  row: Row;
  from: Option;
}
interface Ghost extends Held {
  x: number;
  y: number;
  over?: Option;
}
interface Selection {
  id: string;
  path: string;
  col: number;
  index: number;
}
const selected = (row: Row, col: number, index: number) => ({ id: rowKey(row), path: row.path, col, index });

function locate(groups: LoadedGroup[], picked?: Selection) {
  if (picked) {
    for (const [col, g] of groups.entries()) {
      const index = g.rows.findIndex((r) => rowKey(r) === picked.id || r.path === picked.path);
      if (index >= 0) return selected(g.rows[index]!, col, index);
    }
  }
  const col = groups[picked?.col ?? 0]?.rows.length ? (picked?.col ?? 0) : groups.findIndex((g) => g.rows.length);
  const group = groups[col];
  if (!group) return;
  const index = Math.min(picked?.index ?? 0, group.rows.length - 1);
  return selected(group.rows[index]!, col, index);
}

function hit(box: HTMLElement, x: number, y: number): Option | undefined {
  const inside = (r: DOMRect) => x >= r.left && x < r.right && y >= r.top && y < r.bottom;
  if (!inside(box.getBoundingClientRect())) return;
  for (const column of box.querySelectorAll<HTMLElement>("[data-board-column]")) {
    if (inside(column.getBoundingClientRect())) return column.dataset.option ?? null;
  }
}

function useBoardDrag(groups: LoadedGroup[], offline: boolean, move: (held: Held, to: Option) => void) {
  const root = useRef<HTMLDivElement>(null);
  const [ghost, draw] = useState<Ghost>();
  const stop = useRef<() => void>(undefined);
  const click = useRef<HTMLElement>(undefined);
  const target = useRef<Option | undefined>(undefined);
  const latest = useRef(groups);
  const heldRow = ghost?.row;
  useLayoutEffect(() => {
    latest.current = groups;
    if (offline) stop.current?.();
    else if (heldRow && !groups.some((g) => g.rows.some((row) => row.path === heldRow.path))) {
      stop.current?.();
      useToasts.getState().push({ tone: "warn", title: `‘${titleOf(heldRow)}’이 그사이 목록에서 없어졌습니다.` });
    }
  }, [groups, offline, heldRow]);
  useLayoutEffect(() => () => stop.current?.(), []);
  function press(event: PointerEvent<HTMLButtonElement>, held: Held) {
    const box = root.current!;
    stop.current?.();
    // Capture retargets a plain click to the board. Keep the button until a drag starts.
    click.current = event.currentTarget;
    event.currentTarget.focus({ preventScroll: true });
    let frame = 0;
    let x = 0,
      y = 0;
    const show = () => {
      target.current = hit(box, x, y);
      draw({ ...held, x, y, over: target.current });
    };
    const slide = () => {
      const rect = box.getBoundingClientRect();
      const step = x < rect.left + 40 ? -12 : x >= rect.right - 40 ? 12 : 0;
      if (!step || x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom) return;
      const before = box.scrollLeft;
      box.scrollLeft += step;
      if (box.scrollLeft !== before) {
        show();
        frame = requestAnimationFrame(slide);
      }
    };
    stop.current = followPress(event, {
      hold: box,
      start() {
        click.current = undefined;
      },
      move(nextX, nextY) {
        x = nextX;
        y = nextY;
        show();
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(slide);
      },
      drop(x, y) {
        const over = target.current;
        if (over !== undefined && !latest.current.some((g) => g.option === over)) return;
        const to = hit(box, x, y);
        if (to !== undefined && to !== held.from) move(held, to);
      },
      end() {
        cancelAnimationFrame(frame);
        stop.current = undefined;
        draw(undefined);
        setTimeout(() => {
          click.current = undefined;
        });
      },
    });
  }
  return { root, ghost, press, click };
}

export function BoardView({ view, database, field, fields, groups, more, onOpen, reread }: Props) {
  const { client, state } = useRpcSession();
  const offline = state !== "ready";
  const [picked, pick] = useState<Selection>();
  const [list, show] = useState<Held & { at: DOMRect }>();
  const focus = useRef(false);
  const saved = useKeptRef("db-scroll:" + view, { left: 0, top: 0 });
  const [area, setArea] = useState({ ...saved.current, width: 800, height: 320 });
  const height = 64 + fields.length * 24;
  const count = Math.max(0, ...groups.map((g) => g.rows.length));
  const current = useMemo(() => locate(groups, picked), [groups, picked]);
  const col = current?.col ?? -1;
  const index = current?.index ?? -1;
  if (
    current &&
    (current.id !== picked?.id || col !== picked.col || index !== picked.index || current.path !== picked.path)
  )
    pick(current);
  function move({ row }: Held, value: Option) {
    const was = cellOf(row, field)?.value ?? null;
    if (was === value || offline) return;
    void changeValue(
      client,
      { database, view, path: row.path, row: row.id, title: row.title, field, was, value },
      reread,
    );
  }
  const { root, ghost, press, click } = useBoardDrag(groups, offline, move);
  const scale = Number(document.documentElement.style.zoom) || 1;
  const first = Math.max(0, Math.floor(area.top / height) - 1);
  const last = Math.ceil((area.top + area.height) / height) + 1;
  const left = Math.floor(area.left / WIDTH);
  const right = Math.ceil((area.left + area.width) / WIDTH);
  useEffect(() => {
    const next = groups.find(
      (g, i) => g.more && ((i >= left && i < right && last >= g.rows.length - 10) || (!current && g.count)),
    );
    if (next) more(next.option);
  }, [groups, left, right, last, more, current]);
  useLayoutEffect(() => {
    const box = root.current!;
    const host = box.closest("[data-database-host]");
    const resize = () =>
      setArea((prev) => ({ ...prev, width: box.clientWidth || 800, height: box.clientHeight || 320 }));
    const restore = () => {
      box.scrollLeft = saved.current.left;
      box.scrollTop = saved.current.top;
      resize();
    };
    const observer = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(resize);
    observer?.observe(box);
    restore();
    host?.addEventListener("db-placed", restore);
    return () => {
      observer?.disconnect();
      host?.removeEventListener("db-placed", restore);
    };
  }, [root, saved]);
  const restoreFocus = useCallback(() => {
    root.current?.querySelector<HTMLElement>('[data-board-card] [tabindex="0"]')?.focus({ preventScroll: true });
  }, [root]);
  useLayoutEffect(() => {
    const box = root.current!;
    if (!focus.current || list || current?.id === undefined) return;
    if (document.activeElement === document.body || box.contains(document.activeElement)) restoreFocus();
    if (ghost) return;
    const x = col * WIDTH,
      y = index * height;
    if (x < box.scrollLeft) box.scrollLeft = x;
    else if (x + WIDTH > box.scrollLeft + box.clientWidth) box.scrollLeft = x + WIDTH - box.clientWidth;
    if (y < box.scrollTop) box.scrollTop = y;
    else if (y + height + HEAD > box.scrollTop + box.clientHeight) box.scrollTop = y + height + HEAD - box.clientHeight;
  }, [col, index, current?.id, list, height, root, ghost, restoreFocus]);
  function navigate(event: KeyboardEvent) {
    if (
      !current ||
      event.nativeEvent.isComposing ||
      event.keyCode === 229 ||
      !event.currentTarget.contains(event.target as Node)
    )
      return;
    let c = col,
      i = index;
    switch (event.key) {
      case "ArrowDown":
        i++;
        break;
      case "ArrowUp":
        i--;
        break;
      case "ArrowLeft":
      case "ArrowRight": {
        const step = event.key === "ArrowLeft" ? -1 : 1;
        do {
          c += step;
        } while (groups[c] && !groups[c]!.count);
        break;
      }
      default:
        return;
    }
    event.preventDefault();
    const group = groups[c];
    if (!group) return;
    i = Math.max(0, Math.min(i, group.count - 1));
    const row = group.rows[i];
    if (row) pick(selected(row, c, i));
    else if (group.more) more(group.option);
  }
  return (
    <>
      {offline && <div role="status">데몬에 연결되면 바꿀 수 있습니다.</div>}
      <div
        role="region"
        aria-label="데이터베이스의 보드"
        ref={root}
        className={s.board}
        onKeyDown={navigate}
        onFocus={() => {
          focus.current = true;
        }}
        onBlur={(event) => {
          if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) focus.current = false;
        }}
        onClick={(event) => {
          if (event.target === event.currentTarget && event.detail > 0) click.current?.click();
        }}
        onScroll={(event) => {
          const box = event.currentTarget;
          if (!box.isConnected) return;
          saved.current = { top: box.scrollTop, left: box.scrollLeft };
          setArea({ ...saved.current, width: box.clientWidth || 800, height: box.clientHeight || 320 });
        }}
      >
        <div className={s.lanes} style={{ width: WIDTH * groups.length, height: HEAD + Math.max(count, 2) * height }}>
          {groups.map(({ option, rows, count }, c) => {
            const inView = c >= left && c < right;
            if (!inView && c !== col) return null;
            const name = valueName(field, option);
            const indices = inView ? rows.slice(first, last).map((_, n) => first + n) : [];
            if (c === col && index >= 0 && !indices.includes(index)) indices.push(index);
            return (
              <div
                key={option ?? ""}
                role="group"
                aria-label={name + " " + count}
                className={s.lane}
                data-board-column={c}
                data-option={option ?? undefined}
                data-over={ghost?.over === option || undefined}
                style={{ left: c * WIDTH, width: WIDTH }}
              >
                <div className={s.laneHead}>
                  <span className={s.cut}>{name}</span>
                  <span>{count}</span>
                </div>
                {indices.map((i) => {
                  const row = rows[i]!;
                  const held = { row, from: option };
                  return (
                    <BoardCard
                      key={rowKey(row)}
                      row={row}
                      fields={fields}
                      field={field}
                      top={HEAD + i * height}
                      height={height - 8}
                      offline={offline}
                      selected={c === col && i === index}
                      onFocus={() => pick(selected(row, c, i))}
                      onPress={(event) => press(event, held)}
                      onOpen={() => onOpen(row.path)}
                      onMove={(at) => show({ ...held, at })}
                      onFix={(value) => move(held, value)}
                    />
                  );
                })}
              </div>
            );
          })}
        </div>
      </div>
      {ghost &&
        createPortal(
          <div
            aria-hidden="true"
            data-testid="dragged-card"
            className={s.ghost}
            style={{ left: ghost.x / scale + 8, top: ghost.y / scale + 8, width: WIDTH - 16, height: height - 8 }}
          >
            <CardText row={ghost.row} fields={fields} />
          </div>,
          document.body,
        )}
      {list && (
        <OptionList
          at={list.at}
          field={field}
          value={list.from}
          label="다른 열로 이동"
          onChoose={(value) => {
            show(undefined);
            restoreFocus();
            if (value !== list.from) move(list, value);
          }}
          onClose={() => {
            show(undefined);
            restoreFocus();
          }}
        />
      )}
    </>
  );
}
