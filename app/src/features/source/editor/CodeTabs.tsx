import { type DragEvent, useEffect, useState } from "react";
import type { DocKey } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { Button, EmptyState, useToasts } from "../../../ui";
import { chooseDocumentClose } from "../../documents/closePrompt";
import { keyId } from "../../documents/offlineJournal";
import { needsCloseChoice, useDocuments } from "../../documents/store";
import { openPopout } from "../../terminal/popout";
import s from "../source.module.css";
import { projectTabs, useSource } from "../store";
import { CodeEditor } from "./CodeEditor";
import type { CodeLocation } from "./location";
import type { Group } from "./tabs";

export async function closeCodeTab(key: DocKey) {
  const doc = useDocuments.getState().find(key);
  const choices =
    doc && needsCloseChoice(doc) ? await chooseDocumentClose([doc], new AbortController().signal) : undefined;
  if (doc && needsCloseChoice(doc) && !choices) return false;
  if (await useSource.getState().close(key, doc ? choices?.[doc.id] : undefined, doc)) return true;
  useToasts
    .getState()
    .push({ tone: "warn", title: "파일을 닫지 못했습니다. 편집 내용과 복구본을 확인한 뒤 다시 선택하세요." });
  return false;
}
export function CodeTabs({ root }: { root: string }) {
  const layout = useSource((s) => projectTabs(s, root));
  const [dragging, setDragging] = useState(false);
  const groups: Group[] = layout.tabs.some((t) => t.group === 1 && t.key.root === root) ? [0, 1] : [0];
  return (
    <div className={s.groups} onDragStartCapture={() => setDragging(true)} onDragEndCapture={() => setDragging(false)}>
      {groups.map((group) => (
        <EditorGroup key={group} group={group} root={root} />
      ))}
      {dragging && groups.length === 1 && (
        <section
          className={s.splitDrop}
          aria-label="오른쪽으로 분할"
          onDragOver={(event) => event.preventDefault()}
          onDrop={(event) => {
            event.preventDefault();
            const id = event.dataTransfer.getData("application/x-devbox-code-tab");
            const tab = layout.tabs.find((tab) => tab.id === id && tab.key.root === root);
            if (tab) useSource.getState().send({ type: "move", key: tab.key, group: 1, index: 0 });
            setDragging(false);
          }}
        >
          이쪽으로 끌어 편집기를 나눕니다
        </section>
      )}
    </div>
  );
}
function EditorGroup({ group, root }: { group: Group; root: string }) {
  const layout = useSource((s) => projectTabs(s, root));
  const locations = useSource((s) => s.locations);
  const send = useSource((s) => s.send);
  const [dragging, setDragging] = useState<string>();
  const tabs = layout.tabs.filter((t) => t.group === group && t.key.root === root);
  const active = tabs.find((t) => t.id === layout.active[group]) ?? tabs[0];
  const move = (id: string, index: number) => {
    const tab = layout.tabs.find((t) => t.id === id);
    if (tab) send({ type: "move", key: tab.key, group, index });
  };
  const drop = (event: DragEvent, index: number) => {
    event.preventDefault();
    const id = event.dataTransfer.getData("application/x-devbox-code-tab") || dragging;
    if (id) move(id, index);
    setDragging(undefined);
  };
  return (
    <section
      className={s.group}
      onFocusCapture={(event) => {
        if (active && layout.group !== group && event.target.closest("article"))
          send({ type: "activate", root, id: active.id });
      }}
      aria-label={`${group === 0 ? "왼쪽" : "오른쪽"} 편집기`}
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => drop(e, tabs.length)}
    >
      <div className={s.tabs} role="tablist" aria-label="파일 탭">
        {tabs.map((tab, index) => (
          <div
            key={tab.id}
            className={s.tab}
            data-active={tab.id === active?.id}
            data-preview={!tab.pinned}
            draggable
            onDragStart={(e) => {
              setDragging(tab.id);
              e.dataTransfer.setData("application/x-devbox-code-tab", tab.id);
            }}
            onDragEnd={() => setDragging(undefined)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.stopPropagation();
              drop(e, index);
            }}
          >
            <button
              type="button"
              role="tab"
              aria-selected={tab.id === active?.id}
              title={`${tab.key.root}/${tab.key.path}`}
              onClick={() => send({ type: "activate", root, id: tab.id })}
              onDoubleClick={() => send({ type: "pin", key: tab.key })}
              onKeyDown={(e) => {
                if (e.altKey && e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
                  e.preventDefault();
                  move(tab.id, Math.max(0, index + (e.key === "ArrowRight" ? 1 : -1)));
                }
              }}
            >
              {tab.key.path.split("/").at(-1)}
            </button>
            <button type="button" aria-label={`${tab.key.path} 닫기`} onClick={() => void closeCodeTab(tab.key)}>
              ×
            </button>
          </div>
        ))}
      </div>
      {active ? (
        <>
          <div className={s.toolbar}>
            {!active.pinned && (
              <Button size="sm" onClick={() => send({ type: "pin", key: active.key })}>
                탭 고정
              </Button>
            )}
            <Button
              size="sm"
              onClick={() =>
                send({ type: "move", key: active.key, group: group === 0 ? 1 : 0, index: layout.tabs.length })
              }
            >
              다른 쪽으로 이동
            </Button>
            <Button
              size="sm"
              onClick={() =>
                void openPopout("code", keyId(active.key)).catch(() =>
                  useToasts.getState().push({ tone: "warn", title: "새 창을 열지 못했습니다." }),
                )
              }
            >
              새 창으로
            </Button>
          </div>
          {active.restored ? (
            <RestoredEditor
              key={JSON.stringify([active.id, active.recheck])}
              docKey={active.key}
              location={locations[keyId(active.key)]}
            />
          ) : (
            <CodeEditor docKey={active.key} location={locations[keyId(active.key)]} />
          )}
        </>
      ) : (
        <EmptyState title="파일을 선택하세요" body="파일을 이쪽으로 끌어 편집기를 나눌 수 있습니다." />
      )}
    </section>
  );
}

function RestoredEditor({ docKey, location }: { docKey: DocKey; location?: CodeLocation & { request: number } }) {
  const open = useDocuments((s) => !!s.find(docKey));
  const closing = useDocuments((s) => s.windowClosing);
  const file = useRpcQuery("files.stat", { key: docKey }, { enabled: !open && !closing, staleTime: 0 });
  const checking = closing || file.isFetching || !file.isFetchedAfterMount;
  const failed =
    !open &&
    !checking &&
    (file.isError || !file.data || file.data.kind !== "file" || keyId(file.data.key) !== keyId(docKey));
  // A rejected stat creates no document. Don't let a later reconnect replay that quick open.
  const request = useSource((s) =>
    s.reveal?.root === docKey.root && s.reveal.path === docKey.path ? s.reveal : undefined,
  );
  useEffect(() => {
    if (failed && request && useSource.getState().reveal === request) useSource.setState({ reveal: undefined });
  }, [failed, request]);
  if (!open && checking) return <EmptyState title="저장된 파일을 확인하는 중…" />;
  if (failed)
    return (
      <EmptyState
        title="저장된 파일을 다시 열 수 없습니다"
        body="파일이 이동되거나 삭제되었는지 확인하세요."
        action={<Button onClick={() => void file.refetch()}>다시 확인</Button>}
      />
    );
  return <CodeEditor docKey={docKey} location={location} restored />;
}
