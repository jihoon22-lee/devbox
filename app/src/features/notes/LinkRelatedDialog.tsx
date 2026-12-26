import { Activity, Bot, Folder, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Dialog } from "../../ui";
import { useAgentData } from "../agents/AgentData";
import { stateLabel, toolLabel } from "../agents/model";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { resultLabel } from "../runs/runPresentation";
import { devboxHref, readDevboxLink } from "./devboxLinks";
import { insertRelated, type Related, useRelatedAsk } from "./linkRelated";
import { maskedName } from "./maskedName";
import { noteKey } from "./notePaths";
import s from "./notes.module.css";
import { whyNoSubPage } from "./subPage";

const MAX_ROWS = 20;

interface Group {
  title: string;
  icon: LucideIcon;
  /** `undefined` while they are read. */
  items?: Related[];
  error: RpcError | null;
}

/** Each list on its own: one that cannot be read leaves the others. */
function useGroups(): Group[] {
  const projects = useRpcQuery("projects.list", {});
  const { list, tasks, profiles } = useAgentData();
  // Nobody follows this list while the dialog is closed.
  const runs = useRpcQuery("runtime.runs", { projectId: null, limit: 100 }, { staleTime: 0 });
  const tools = profiles.data?.items;
  return useMemo(() => {
    const names = new Map(projects.data?.items.map(({ id, name }) => [id, name]));
    const started = (ms: number) => new Date(ms).toLocaleString("ko-KR");
    return [
      {
        title: "프로젝트",
        icon: Folder,
        error: projects.error,
        items: projects.data?.items.map(({ id, name, path }) => ({
          link: { kind: "project", id },
          name,
          detail: path,
        })),
      },
      {
        title: "에이전트 작업",
        icon: Bot,
        error: list.error,
        items:
          list.data &&
          tasks.map((task) => ({
            link: { kind: "task", id: task.id },
            name: task.title,
            detail: `${toolLabel(tools, task.profile)} · ${stateLabel(task.state, task.firstInstruction)}`,
          })),
      },
      {
        title: "실행",
        icon: Activity,
        error: runs.error,
        items: runs.data?.items.map((run) => ({
          link: { kind: "run", id: run.id },
          name: `${run.defId} 실행`,
          detail: [resultLabel(run), started(run.startedMs), run.projectId === null ? "개인" : names.get(run.projectId)]
            .filter(Boolean)
            .join(" · "),
        })),
      },
    ];
  }, [projects.data, projects.error, list.data, list.error, tasks, tools, runs.data, runs.error]);
}

function RelatedList({ onChoose }: { onChoose(item: Related): void }) {
  const [text, setText] = useState("");
  const wanted = text.normalize("NFC").trim().toLowerCase();
  // A link the note could not follow is not offered.
  const fits = ({ link, name }: Related) =>
    name.normalize("NFC").toLowerCase().includes(wanted) && readDevboxLink(devboxHref(link)) !== null;
  return (
    <>
      <label className={s.field}>
        이름으로 찾기
        <input type="search" value={text} onChange={(event) => setText(event.currentTarget.value)} />
      </label>
      {useGroups().map(({ title, icon: Icon, items, error }) => {
        const found = items?.filter(fits);
        return (
          <section key={title} aria-label={title}>
            <h3 className={s.panelTitle}>{title}</h3>
            {error && <p role="alert">{messageText(error.code, error.detail, error.diagnosticId)}</p>}
            {!error && !found && <p className={s.notice}>읽는 중…</p>}
            {found?.length === 0 && <p className={s.notice}>고를 것이 없습니다.</p>}
            <ul className={s.results}>
              {found?.slice(0, MAX_ROWS).map((item) => (
                <li key={item.link.id} className={`${s.treeRow} ${s.noteRow}`}>
                  <button type="button" className={s.treeButton} title={item.detail} onClick={() => onChoose(item)}>
                    <Icon size={14} aria-hidden="true" />
                    <span className={s.treeLabel}>{item.name}</span>
                    <span className={s.where}>{item.detail}</span>
                  </button>
                </li>
              ))}
            </ul>
            {found && found.length > MAX_ROWS && (
              <p className={s.notice}>앞의 20개만 보입니다. 이름을 더 넣어 주세요.</p>
            )}
          </section>
        );
      })}
    </>
  );
}

/** [관련 작업 연결] of the note `path`: its press, and the dialog for the document the note was at that moment. */
export function useLinkRelated(path: string) {
  const { client } = useRpcSession();
  const [docId, setDocId] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const done = useRef<string>(undefined);
  /** The item whose name is being masked. A dialog that is closed meanwhile drops it. */
  const chosen = useRef<{ item: Related }>(undefined);
  const close = () => {
    chosen.current = undefined;
    setDocId(undefined);
  };
  const ask = () => {
    if (whyNoSubPage(path)) return;
    setFailure(undefined);
    setDocId(useDocuments.getState().find(noteKey(path))?.id);
  };
  const asked = useRelatedAsk((state) => state.path === path);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only what the palette asks opens it.
  useEffect(() => {
    if (!asked) return;
    useRelatedAsk.setState({ path: undefined });
    ask();
  }, [asked]);
  const choose = async (item: Related) => {
    if (!docId || chosen.current) return;
    const own = { item };
    chosen.current = own;
    const name = await maskedName(client, item.name).catch((error) =>
      error instanceof RpcError ? error : new RpcError("internal"),
    );
    if (chosen.current !== own) return;
    chosen.current = undefined;
    const reason =
      name instanceof RpcError
        ? messageText(name.code, name.detail, name.diagnosticId)
        : insertRelated(docId, { ...item, name });
    setFailure(reason);
    if (reason) return;
    done.current = docId;
    close();
  };
  const dialog = (
    <Dialog
      open={docId !== undefined}
      onOpenChange={(open) => !open && close()}
      title="관련 작업 연결"
      width={560}
      onCloseAutoFocus={(event) => {
        const editor = done.current && activeEditors.get(done.current);
        done.current = undefined;
        if (!editor) return;
        event.preventDefault();
        editor.focus();
      }}
    >
      {failure && <p role="alert">링크를 넣지 못했습니다. {failure}</p>}
      <RelatedList onChoose={(item) => void choose(item)} />
    </Dialog>
  );
  return { ask, dialog };
}
