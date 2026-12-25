import { Component, type ReactNode, useLayoutEffect, useState } from "react";
import type { Incomplete, View } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, useToasts } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { BoardView } from "./BoardView";
import { ChangeNotes } from "./ChangeNotes";
import s from "./database.module.css";
import { type Goal, NewTitle } from "./newTitle";
import { editableDefinition, ProblemPage } from "./ProblemPage";
import { RowActions } from "./RowActions";
import { TableView } from "./TableView";
import { useDatabase } from "./useDatabase";
import { ViewTabs } from "./ViewTabs";

interface Props {
  path: string;
  text: () => string;
  onOpen(path: string, show?: "behind"): void;
  onSource(line: number): void;
}

function Warnings({ incomplete }: { incomplete: Incomplete }) {
  const { scanning, failed, unread, unreadPaths } = incomplete;
  return (
    <div role="status">
      {scanning && <div>노트를 읽는 중입니다. 아직 보이지 않는 행이 있을 수 있습니다.</div>}
      {failed && <div>읽지 못한 폴더나 노트가 있거나 노트가 2만 개를 넘어 빠진 행이 있을 수 있습니다.</div>}
      {unread > 0 && (
        <>
          <div>글로 읽지 못한 노트 {unread}개는 확인하지 못했습니다.</div>
          {unreadPaths.slice(0, 5).map((path) => (
            <div key={path}>{visible(path)}</div>
          ))}
        </>
      )}
    </div>
  );
}

function Database(props: Props) {
  const [goal, select] = useState<Goal>();
  const [chosen, choose] = useKept<string | undefined>("db-view", undefined);
  const { loaded, error, loading, more, reload, hold } = useDatabase(props.path, chosen, (fallback) => {
    useToasts.getState().push({ tone: "warn", title: `고른 보기가 없어져 ‘${visible(fallback.name)}’를 보입니다.` });
    choose(fallback.id);
  });
  const { state, client } = useRpcSession();
  const answer = loaded?.answer;
  const view = answer?.definition?.views.find((view) => view.id === answer.view);
  // Only the tabs survive a cold read. Rows and counts belong to their own answers.
  const [previous, setPrevious] = useState<View[]>([]);
  const views = answer?.definition?.views;
  const verified = !!editableDefinition(answer);
  useLayoutEffect(() => {
    if (views) setPrevious(views);
  }, [views]);
  const missing = error?.code === "notes.not_found";
  const showError = !missing && error && state === "ready" && error.code !== "connection_lost";
  const fields = answer?.definition?.fields ?? [];
  const groupBy = fields.find((field) => field.key === view?.groupBy);
  const loadMore = (option: string | null) => {
    if (!error && !loading) more(option);
  };
  const columns = view?.columns.flatMap((key) => fields.filter((field) => field.key === key)) ?? [];
  return (
    <div className={s.block} aria-busy={loading}>
      <div className={s.viewLine}>
        {!missing && !answer?.problem && (verified || view || (!answer && previous.length > 0)) && (
          <ViewTabs
            hold={hold}
            reload={reload}
            views={views ?? previous}
            active={answer ? view?.id : chosen}
            answer={answer}
            onSelect={(id) => {
              select(undefined);
              choose(id);
            }}
          />
        )}
        <RowActions
          onOpen={props.onOpen}
          key={props.path}
          loaded={loaded}
          blocked={!!error}
          loading={loading}
          more={loadMore}
          reload={reload}
          select={select}
        />
      </div>
      {missing && <div>노트가 저장되면 데이터베이스가 보입니다.</div>}
      {showError && (
        <div role="alert">
          {loaded && <div>최신 내용을 읽지 못했습니다. 앞서 읽은 값을 보입니다.</div>}
          {error.code === "internal" ? (
            <div>노트 가운데 읽지 못한 것이 있어 답하지 못했습니다.</div>
          ) : (
            !loaded && <div>{messageFor(error.code, error.detail).title}</div>
          )}
          <Button
            size="sm"
            aria-disabled={loading}
            onClick={() => {
              if (!loading) void reload();
            }}
          >
            다시 읽기
          </Button>
        </div>
      )}
      {!answer && loading && <div role="status">읽는 중…</div>}
      {answer?.incomplete && <Warnings incomplete={answer.incomplete} />}
      {view?.type === "table" && state !== "ready" && <div role="status">데몬에 연결되면 바꿀 수 있습니다.</div>}
      <ChangeNotes
        shown={[...(view?.columns ?? []), ...(view?.groupBy ? [view.groupBy] : [])]}
        path={props.path}
        fields={fields}
        groups={loaded?.groups}
        id={answer?.id}
        verified={verified}
        reread={reload}
      />
      {missing ? null : answer?.problem ? (
        <ProblemPage {...props} problem={answer.problem} id={answer.id} />
      ) : (
        answer &&
        loaded &&
        (view ? (
          view.type === "board" && groupBy && answer.definition ? (
            <BoardView
              key={JSON.stringify([
                view.id,
                answer.path,
                answer.definition.id,
                groupBy.key,
                groupBy.type,
                groupBy.options,
              ])}
              view={view.id}
              field={groupBy}
              failed={!!error}
              fields={columns}
              groups={loaded.groups}
              more={loadMore}
              onOpen={props.onOpen}
              reread={reload}
              database={{ path: answer.path, id: answer.definition.id, fieldsRev: answer.definition.fieldsRev }}
            />
          ) : answer.total === 0 ? (
            <div>행이 없습니다.</div>
          ) : answer.count === 0 ? (
            <div>필터에 맞는 행이 없습니다. 전체 {answer.total}개.</div>
          ) : (
            <NewTitle.Provider value={goal}>
              <TableView
                edit={
                  answer.definition
                    ? {
                        client,
                        hold,
                        reread: reload,
                        database: {
                          path: answer.path,
                          id: answer.definition.id,
                          fieldsRev: answer.definition.fieldsRev,
                        },
                        offline: state !== "ready",
                      }
                    : undefined
                }
                key={view.id}
                view={view.id}
                fields={columns}
                groups={loaded.groups}
                more={loadMore}
                onOpen={props.onOpen}
              />
            </NewTitle.Provider>
          )
        ) : null)
      )}
    </div>
  );
}

class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? (
      <div role="alert">
        이 보기를 그리지 못했습니다.{" "}
        <Button size="sm" onClick={() => this.setState({ failed: false })}>
          다시 그리기
        </Button>
      </div>
    ) : (
      this.props.children
    );
  }
}

export function DatabaseBlock(props: Props): ReactNode {
  return (
    <Boundary key={props.path}>
      <Database {...props} />
    </Boundary>
  );
}
