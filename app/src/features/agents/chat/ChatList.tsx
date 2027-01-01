import { useVirtualizer, type VirtualItem } from "@tanstack/react-virtual";
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { usePageVisible } from "../../../shell/visibility";
import { Button, useToasts } from "../../../ui";
import { ReplayHost } from "../../connections/ReplayButton";
import { answerParcel, sendToNote } from "../../notes/sendToNote";
import { SelectionMenu } from "../../tools/transforms/SelectionMenu";
import { collect } from "../context/shelf";
import { capture } from "../context/sources";
import { QueryError } from "../detail/QueryError";
import { type AgentTask, toolLabel } from "../model";
import { SurfaceHost } from "../structured/SurfaceButton";
import s from "./Chat.module.css";
import { ChatRow, RowsContext } from "./ChatRow";
import { EndButton, type Left } from "./EndButton";
import type { Feed } from "./feed";
import { useAsList } from "./listHandle";
import { ListScroll } from "./listScroll";
import { ReadingPlace } from "./markdown/deferredParts";
import { openedOf } from "./opened";
import { readPlace, savePlace } from "./places";
import { positionOf } from "./rowPlace";
import { useEdges, useFeedStatus, useOpenRows, usePositions } from "./useFeed";
import { endsDrag, selectsRow, useCopiedRows, useSelectedRows } from "./useSelectedRows";
import { ToolHeading, useToolGroups } from "./useToolGroups";

export { type ListHandle, useList } from "./listHandle";

/** The list stood still this long: the place is kept. */
const STILL_MS = 1000;

async function copySelection(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    useToasts.getState().push({ tone: "warn", title: "클립보드에 복사하지 못했습니다" });
  }
}

/** The heights the rows had, of use while the list is as wide and as large as then. */
interface Sizes {
  rows: VirtualItem[];
  width: number;
  zoom: string;
}
const zoom = () => document.documentElement.style.zoom;

/**
 * The rows of a conversation. Only those near the screen are drawn. The list follows its end while the
 * reader is there, waits at a request that wants an answer, and otherwise keeps the line being read.
 */
export function ChatList({ feed, task, popout = false }: { feed: Feed; task: AgentTask; popout?: boolean }): ReactNode {
  const held = usePositions(feed);
  const open = useOpenRows(feed);
  const { older, newer } = useEdges(feed);
  const { loading, error } = useFeedStatus(feed);
  const { client, state } = useRpcSession();
  const visible = usePageVisible();
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const box = useRef<HTMLDivElement>(null);
  const selected = useSelectedRows(box);
  const opened = openedOf(task.id);
  const [place] = useState(() => readPlace(task.id, popout));
  const [scroll] = useState(
    () =>
      new ListScroll(
        feed,
        place,
        openedOf(task.id).get("left") as Left | undefined,
        redraw,
        () => client.state === "ready",
        selected,
      ),
  );
  scroll.feed = feed;
  const tools = useToolGroups(feed, held, open, opened, scroll, box, selected);
  const positions = tools.positions;
  scroll.displayed = positions;
  scroll.manual = tools.manual;
  const picked = useCopiedRows(box, feed, opened, tools.folded);
  const [sizes] = useState(() => ({ kept: openedOf(task.id).get("sizes") as Sizes | undefined }));

  const virtual = useVirtualizer<HTMLDivElement, HTMLDivElement>({
    count: positions.length,
    getScrollElement: () => box.current,
    getItemKey: useCallback((index: number) => positions[index]!, [positions]),
    estimateSize: () => 90,
    overscan: 4,
    anchorTo: "end",
    // The library follows late when text comes fast: the list does it.
    followOnAppend: false,
    scrollEndThreshold: scroll.following && !scroll.holding ? 40 : -1,
    initialMeasurementsCache: sizes.kept?.rows,
    // A new one when rows open or close, so that the drawn rows are chosen again.
    rangeExtractor: useMemo(() => scroll.drawn(positions, open), [scroll, positions, open]),
    observeElementOffset: scroll.observe,
  });
  virtual.shouldAdjustScrollPositionOnItemSizeChange = scroll.adjusts;

  const keep = useCallback(() => {
    const place = scroll.place();
    if (place !== null) savePlace(task.id, popout, place);
  }, [scroll, task.id, popout]);

  // Before the first drawing is on screen: where the list begins.
  useLayoutEffect(() => {
    const el = box.current!;
    const { kept } = sizes;
    const known = kept?.width === el.clientWidth && kept.zoom === zoom();
    if (kept && !known) {
      sizes.kept = undefined;
      virtual.measure();
    }
    scroll.begin(el, virtual, known);
    return () => {
      keep();
      scroll.close();
      openedOf(task.id).set("left", scroll.left);
      openedOf(task.id).set("sizes", { rows: virtual.takeSnapshot(), width: el.clientWidth, zoom: zoom() });
    };
  }, [scroll, virtual, sizes, keep, task.id]);
  // After every drawing: rows came, went or grew.
  useLayoutEffect(scroll.step);
  // Read again after a lost connection, a hidden window or an error.
  const ready = visible && state === "ready";
  // biome-ignore lint/correctness/useExhaustiveDependencies: Another feed answers nothing that this one was asked.
  useEffect(() => (ready ? scroll.forget : undefined), [scroll, feed, ready]);
  // Apart from it: an error that comes meanwhile does not stop a read that is out.
  // biome-ignore lint/correctness/useExhaustiveDependencies: What the read depends on.
  useEffect(() => {
    if (ready) scroll.read();
  }, [scroll, feed, ready, error]);
  useEffect(() => {
    if (!visible) keep();
  }, [visible, keep]);
  useEffect(() => {
    // The composer or the queue under the list took some of its height, or gave it back.
    const sized = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(scroll.resized);
    sized?.observe(box.current!);
    window.addEventListener("pagehide", keep);
    return () => {
      sized?.disconnect();
      window.removeEventListener("pagehide", keep);
    };
  }, [scroll, keep]);
  const still = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(still.current), []);
  useAsList(scroll);

  const tool = toolLabel(profiles, task.profile);
  const { id, title, workdir, projectId } = task;
  const rows = useMemo(
    () => ({ id, title, workdir, tool, projectId: projectId ?? undefined }),
    [id, title, workdir, tool, projectId],
  );
  const list = (
    <SelectionMenu
      className={s.items}
      label="대화 선택 영역"
      tabIndex={-1}
      getSelection={picked}
      items={[
        { label: "복사", onSelect: copySelection },
        {
          label: "참고 자료에 담기",
          onSelect: (text) =>
            void collect(client, () =>
              capture(client, {
                kind: "answer",
                target: id,
                task: id,
                projectId: projectId ?? undefined,
                excerpt: text,
                start: 1,
                end: text.split("\n").length,
                revision: "unknown",
              }),
            ),
        },
        { label: "노트로 보내기", onSelect: (text) => sendToNote(answerParcel(rows, text)) },
      ]}
    >
      <div
        ref={box}
        className={s.log}
        role="log"
        aria-label="대화"
        aria-live="off"
        tabIndex={0}
        data-following={scroll.following}
        onScroll={() => {
          scroll.scrolled();
          clearTimeout(still.current);
          still.current = setTimeout(keep, STILL_MS);
        }}
        onWheel={scroll.wheel}
        onPointerDown={scroll.takeOver}
        onKeyDown={(event) => {
          const first = () => virtual.getVirtualItems().find(({ size, end }) => size && end > box.current!.scrollTop);
          if (!selectsRow(event, box.current!, () => first()?.key as number | undefined)) scroll.key(event);
        }}
        onClickCapture={(event) => {
          if (endsDrag(event)) event.stopPropagation();
          else scroll.pressed(event);
        }}
        onInput={scroll.typed}
        onPointerOver={(event) => scroll.use("pointed", positionOf(event.target))}
        onPointerLeave={() => scroll.use("pointed", undefined)}
        onFocus={(event) => scroll.use("focused", positionOf(event.target))}
        onBlur={(event) => {
          // The whole window lost it: the element still has it when the user comes back.
          if (!event.relatedTarget && document.activeElement === event.target) return;
          scroll.use(
            "focused",
            box.current?.contains(event.relatedTarget) ? positionOf(event.relatedTarget) : undefined,
          );
        }}
      >
        {loading && <p className={s.note}>대화를 불러오는 중…</p>}
        {!loading && !error && positions.length === 0 && (
          <p className={s.note}>
            {task.imported && task.state === "closed"
              ? `${tool}는 지난 내용을 알려 주지 않습니다. 이어서 하면 도구는 앞의 대화를 기억한 채 답합니다.`
              : "아직 주고받은 내용이 없습니다"}
          </p>
        )}
        <div
          className={s.rows}
          style={{ height: virtual.getTotalSize(), visibility: scroll.hidden ? "hidden" : undefined }}
        >
          <ReadingPlace.Provider value={place}>
            <RowsContext.Provider value={rows}>
              {virtual.getVirtualItems().map((item) => {
                const position = item.key as number;
                const group = tools.groups.get(position);
                const folded = group && !group.expanded;
                return (
                  <div
                    key={item.key}
                    ref={virtual.measureElement}
                    data-index={item.index}
                    style={{ transform: `translateY(${item.start}px)` }}
                  >
                    {tools.manual && older && item.index === 0 && (
                      <Button size="sm" onClick={() => void scroll.jump(held[0]! - 1, "box")}>
                        이전 내용 보기
                      </Button>
                    )}
                    {group && (
                      <div
                        key="summary"
                        className={s.row}
                        data-row={folded ? position : undefined}
                        tabIndex={folded ? -1 : undefined}
                      >
                        <div data-row-text>
                          <ToolHeading group={group} toggle={tools.toggle} />
                        </div>
                      </div>
                    )}
                    {!folded && <ChatRow key="row" feed={feed} position={position} height={item.size} />}
                    {tools.manual && newer && item.index === positions.length - 1 && (
                      <Button size="sm" onClick={() => void scroll.jump(held.at(-1)! + 1, "box")}>
                        다음 내용 보기
                      </Button>
                    )}
                  </div>
                );
              })}
            </RowsContext.Provider>
          </ReadingPlace.Provider>
        </div>
      </div>
      {/* Over the rows: none of them is pushed away. */}
      {(error || (older && !tools.manual && scroll.asked === positions[0])) && (
        <div className={s.over}>
          <QueryError query={{ error, refetch: async () => feed.retry() }} />
          {!error && <p className={s.note}>앞 내용을 불러오는 중…</p>}
        </div>
      )}
      {!scroll.following && positions.length > 0 && (
        <EndButton
          feed={feed}
          left={scroll.left}
          onPress={() => {
            // The button goes away.
            box.current?.focus({ preventScroll: true });
            scroll.toEnd();
          }}
        />
      )}
    </SelectionMenu>
  );
  return (
    <SurfaceHost key={id} writable={task.mode === "chat" && task.state !== "closed"}>
      <ReplayHost feed={feed}>{list}</ReplayHost>
    </SurfaceHost>
  );
}
