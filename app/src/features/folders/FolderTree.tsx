import { useInfiniteQuery } from "@tanstack/react-query";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useCallback } from "react";
import type { RpcError } from "../../rpc/client";
import type { FolderCursor, FolderEntry } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { FolderProblem } from "./FolderProblem";
import s from "./Folders.module.css";

interface Props {
  view: string;
  selected?: string;
  /** Held outside: a reopened view starts its rows again. */
  expanded: ReadonlySet<string>;
  onToggle: (dir: string) => void;
  onSelect: (path: string) => void;
  lost: (cause: RpcError) => void;
}

export function FolderTree(props: Props) {
  return <Folder {...props} dir="" />;
}

function Folder({ dir, ...props }: Props & { dir: string }) {
  const { client, state, generation } = useRpcSession();
  // Hidden names are listed: the view has no switch for them, and reading changes nothing.
  const params = { view: props.view, dir, showHidden: true };
  const query = useInfiniteQuery({
    queryKey: ["folders.tree", params],
    initialPageParam: null as FolderCursor | null,
    queryFn: ({ pageParam, signal }) => client.call("folders.tree", { ...params, cursor: pageParam }, { signal }),
    getNextPageParam: (page) => page.nextCursor ?? undefined,
    enabled: state === "ready",
    networkMode: "always",
    retry: false,
    // A reopened dialog gets the same view ID, and the folder may have changed since.
    staleTime: 0,
    meta: { generation },
  });
  // Below the rows, so out of sight in a long folder.
  const reveal = useCallback((node: HTMLElement | null) => node?.scrollIntoView({ block: "nearest" }), []);
  const rows = query.data?.pages.flatMap((page) => page.entries) ?? [];
  return (
    <>
      {query.isPending && (
        <p role="status" className={s.note}>
          파일 불러오는 중…
        </p>
      )}
      {query.error && !query.isFetchNextPageError && (
        <FolderProblem error={query.error as RpcError} lost={props.lost} />
      )}
      <ul className={s.tree} aria-label={dir || "폴더의 파일"}>
        {rows.map((entry) => (
          <Row key={entry.name} entry={entry} path={dir ? `${dir}/${entry.name}` : entry.name} {...props} />
        ))}
      </ul>
      {query.hasNextPage && (
        <Button size="sm" disabled={query.isFetchingNextPage} onClick={() => void query.fetchNextPage()}>
          파일 더 보기
        </Button>
      )}
      {query.isFetchNextPageError && (
        <div ref={reveal}>
          <FolderProblem error={query.error as RpcError} lost={props.lost} />
        </div>
      )}
      {query.data && !rows.length && <p className={s.note}>빈 폴더입니다.</p>}
    </>
  );
}

function Row({ entry, path, ...props }: Props & { entry: FolderEntry; path: string }) {
  // A link may lead out of the folder, so it is only named.
  if (entry.kind === "symlink")
    return (
      <li className={s.link}>
        <span>{entry.name}</span>
        <small>링크</small>
      </li>
    );
  const directory = entry.kind === "directory";
  const expanded = props.expanded.has(path);
  const Chevron = expanded ? ChevronDown : ChevronRight;
  return (
    <li>
      <button
        type="button"
        className={directory ? s.entry : `${s.entry} ${s.leaf}`}
        aria-expanded={directory ? expanded : undefined}
        aria-current={props.selected === path || undefined}
        onClick={() => (directory ? props.onToggle(path) : props.onSelect(path))}
      >
        {directory && <Chevron size={14} aria-hidden="true" />}
        <span>{entry.name}</span>
      </button>
      {directory && expanded && <Folder {...props} dir={path} />}
    </li>
  );
}
