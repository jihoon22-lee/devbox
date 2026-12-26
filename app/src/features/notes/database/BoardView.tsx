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
import { changeValue, useRowChanges, valueName } from "./rowChanges";
import { beginRow, type RowEvidence, watchRow } from "./rowEvidence";
import { type LoadedGroup, rowKey } from "./useDatabase";

const WIDTH = 264;
const HEAD = 36;
interface Props {
  failed: boolean;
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
  evidence?: RowEvidence;
  database: ShownDatabase;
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

type Goal = { option: Option; index: number } | { option: Option; row: Row; waiting?: boolean };
function locate(
  groups: LoadedGroup[],
  picked?: Selection,
  goal?: Goal,
): { current?: Selection; load?: LoadedGroup; done?: boolean } {
  const destination =
    goal && !("waiting" in goal && goal.waiting) ? groups.find((g) => g.option === goal.option) : undefined;
  if (goal && destination) {
    const index =
      "index" in goal
        ? Math.min(goal.index, destination.count - 1)
        : destination.rows.findIndex((r) => (goal.row.id ? rowKey(r) === goal.row.id : r.path === goal.row.path));
    const row = destination.rows[index];
    if (row) return { current: selected(row, groups.indexOf(destination), index), done: true };
  }
  if (picked) {
    for (const [col, g] of groups.entries()) {
      const index = g.rows.findIndex((r) => rowKey(r) === picked.id);
      if (index >= 0)
        return {
          current: selected(g.rows[index]!, col, index),
          load: goal && "index" in goal && destination?.more ? destination : undefined,
        };
    }
  }
  // Absence in a prefix does not mean the filter removed the moved card.
  if (destination?.more) return { load: destination };
  const col = groups[picked?.col ?? 0]?.rows.length ? (picked?.col ?? 0) : groups.findIndex((g) => g.rows.length);
  const group = groups[col];
  if (!group) return { done: true };
  const index = Math.min(picked?.index ?? 0, group.rows.length - 1);
  return { current: selected(group.rows[index]!, col, index), done: true };
}

function hit(box: HTMLElement, x: number, y: number): Option | undefined {
  if (x < 0 || y < 0 || x >= window.innerWidth || y >= window.innerHeight) return;
  // Pointer capture retargets the event even over a clipped or covered lane.
  const lane = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-board-column]");
  if (lane?.closest("[data-board]") === box) return lane.dataset.option ?? null;
}

function present(groups: LoadedGroup[], held: Row, field?: Field) {
  return groups.some((g) =>
    g.rows.some(
      (row) =>
        row.path === held.path &&
        row.id === held.id &&
        !row.problem &&
        (!field ||
          (cellOf(row, field)?.issue?.kind !== "unread" &&
            (cellOf(row, field)?.value ?? null) === (cellOf(held, field)?.value ?? null))),
    ),
  );
}

function useBoardDrag(groups: LoadedGroup[], offline: boolean, move: (held: Held, to: Option) => void) {
  const root = useRef<HTMLDivElement>(null);
  const [ghost, draw] = useState<Ghost>();
  const stop = useRef<() => void>(undefined);
  const click = useRef<HTMLElement>(undefined);
  const target = useRef<Option | undefined>(undefined);
  const latest = useRef(groups);
  const active = useRef<Row>(undefined);
  useLayoutEffect(() => {
    latest.current = groups;
    const heldRow = active.current;
    if (offline) stop.current?.();
    else if (heldRow && !present(groups, heldRow)) {
      stop.current?.();
      useToasts.getState().push({ tone: "warn", title: `‘${titleOf(heldRow)}’이 그사이 목록에서 없어졌습니다.` });
    }
  }, [groups, offline]);
  useLayoutEffect(() => () => stop.current?.(), []);
  function press(event: PointerEvent<HTMLButtonElement>, held: Held) {
    const box = root.current!;
    stop.current?.();
    // Capture retargets a plain click to the board. Keep the button until a drag starts.
    const release = held.evidence && watchRow(held.evidence);
    active.current = held.row;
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
        release?.();
        cancelAnimationFrame(frame);
        stop.current = undefined;
        active.current = undefined;
        draw(undefined);
        setTimeout(() => {
          click.current = undefined;
        });
      },
    });
  }
  return { root, ghost, press, click };
}

export function BoardView({ failed, view, database, field, fields, groups, more, onOpen, reread }: Props) {
  const { client, state } = useRpcSession();
  const closing = useRowChanges((s) => s.frozen);
  const offline = state !== "ready" || closing;
  const [picked, pick] = useState<Selection>();
  const [list, show] = useState<Held & { at: DOMRect }>();
  useLayoutEffect(() => list?.evidence && watchRow(list.evidence), [list]);
  const focus = useRef(false);
  const [goal, aim] = useState<Goal>();
  if (list && (offline || !present(groups, list.row, field))) show(undefined);
  const saved = useKeptRef("db-scroll:" + view, { left: 0, top: 0 });
  const [area, setArea] = useState({ ...saved.current, width: 800, height: 320 });
  const height = 64 + fields.length * 24;
  const count = Math.max(0, ...groups.map((g) => g.rows.length));
  const { current, load, done } = useMemo(
    () => locate(groups, picked, failed ? undefined : goal),
    [groups, picked, goal, failed],
  );
  if (goal && (failed || (done && !("waiting" in goal && goal.waiting)))) aim(undefined);
  const col = current?.col ?? -1;
  const index = current?.index ?? -1;
  if (
    current &&
    (current.id !== picked?.id || col !== picked.col || index !== picked.index || current.path !== picked.path)
  )
    pick(current);
  function move({ row, database: shown, evidence }: Held, value: Option) {
    const was = cellOf(row, field)?.value ?? null;
    if (was === value || offline || !present(groups, row)) return;
    if (value !== null && !field.options?.some((option) => option.value === value)) return;
    // Only the answer knows whether the destination can contain this card.
    const request = { option: value, row, waiting: true };
    aim(request);
    void changeValue(
      client,
      { database: shown, evidence, view, path: row.path, row: row.id, title: row.title, field, was, value },
      (answer) => {
        aim((previous) =>
          previous !== request
            ? previous
            : answer.left
              ? undefined
              : { option: value, row: { ...row, id: answer.row } },
        );
        return reread();
      },
    ).then(() => aim((previous) => (previous === request ? undefined : previous)));
  }
  const { root, ghost, press, click } = useBoardDrag(groups, offline, move);
  const scale = Number(document.documentElement.style.zoom) || 1;
  const first = Math.max(0, Math.floor(area.top / height) - 1);
  const last = Math.ceil((area.top + area.height) / height) + 1;
  const left = Math.floor(area.left / WIDTH);
  const right = Math.ceil((area.left + area.width) / WIDTH);
  useEffect(() => {
    const next =
      load ??
      groups.find(
        (g, i) => g.more && ((i >= left && i < right && last >= g.rows.length - 10) || (!current && g.count)),
      );
    if (next) more(next.option);
  }, [groups, left, right, last, more, current, load]);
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
    if (!focus.current || list) return;
    if (current?.id === undefined) {
      if (document.activeElement === document.body) box.focus({ preventScroll: true });
      return;
    }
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
    if (row) {
      aim(undefined);
      pick(selected(row, c, i));
    } else if (group.more) aim({ option: group.option, index: i });
  }
  return (
    <>
      {offline && !closing && <div role="status">데몬에 연결되면 바꿀 수 있습니다.</div>}
      <div
        role="region"
        data-board=""
        tabIndex={!current ? 0 : undefined}
        aria-label="데이터베이스의 보드"
        ref={root}
        className={s.board}
        onKeyDown={navigate}
        onFocus={() => {
          focus.current = true;
        }}
        onBlur={(event) => {
          const box = event.currentTarget;
          const previous = event.target;
          const leave = () => {
            if (box.contains(document.activeElement)) return;
            focus.current = false;
            aim(undefined);
          };
          if (!event.relatedTarget)
            queueMicrotask(() => {
              if (previous.isConnected) leave();
            });
          else if (!box.contains(event.relatedTarget)) leave();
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
                  const hold = () => ({ database, row, from: option, evidence: beginRow(database.id, row) });
                  return (
                    <BoardCard
                      key={rowKey(row)}
                      row={row}
                      database={database.id}
                      fields={fields}
                      field={field}
                      top={HEAD + i * height}
                      height={height - 8}
                      offline={offline}
                      selected={c === col && i === index}
                      onFocus={() => {
                        if (c !== col || i !== index) aim(undefined);
                        pick(selected(row, c, i));
                      }}
                      onPress={(event) => press(event, hold())}
                      onOpen={() => onOpen(row.path)}
                      onMove={(at) => show({ ...hold(), at })}
                      onFix={(value) => move(hold(), value)}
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
