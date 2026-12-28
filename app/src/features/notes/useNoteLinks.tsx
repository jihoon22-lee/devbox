import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Dialog, useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { findPane, openPane } from "../../workbench/layout";
import { usePane } from "../../workbench/pane";
import { useWorkbench } from "../../workbench/store";
import { type Target, targetKey } from "../../workbench/target";
import { openDevboxLink, readDevboxLink } from "./devboxLinks";
import { followable, type NoteLink, resolveLink } from "./linkTarget";
import { NoteRow } from "./NoteRow";
import { folderOf, noteTarget, stem } from "./notePaths";
import { forgetPlace, requestPlace } from "./notePlace";
import s from "./notes.module.css";
import { useNoteTree } from "./useNoteTree";

/** One number for every press: only the answer to the last one is used. */
let presses = 0;

interface Candidates {
  from: string;
  paths: string[];
  heading?: string;
}

function Choice({ paths, onChoose, onClose }: { paths: string[]; onChoose(path: string): void; onClose(): void }) {
  const items = useNoteTree().data?.items;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()} title="어느 노트를 열까요?">
      <div className={s.results}>
        {paths.map((path) => (
          <NoteRow
            key={path}
            path={path}
            title={items?.find((item) => item.path === path)?.title.trim() || stem(path)}
            folder={folderOf(path)}
            onChoose={() => onChoose(path)}
          />
        ))}
      </div>
    </Dialog>
  );
}

/**
 * The one way the links of the note `path` are followed. `choice` asks which of several notes.
 * `onOpenTarget` opens what a `devbox:` link names; a popout has none.
 */
export function useNoteLinks(
  path: string,
  onOpen: (path: string, show?: "behind") => void,
  onOpenTarget?: (target: Target, show?: "behind") => void,
): { follow(link: NoteLink): void; choice: ReactNode } {
  const { client } = useRpcSession();
  const { id } = usePane();
  // The same pane can move away and back while a relative link is being resolved.
  const shown = useRef({ path });
  useLayoutEffect(() => {
    shown.current = { path };
  }, [path]);
  const [candidates, setCandidates] = useState<Candidates>();
  useEffect(() => setCandidates((now) => (now?.from === path ? now : undefined)), [path]);

  // Whether the note has a screen, now or when its pane can be made, that would go to a place.
  const taken = (to: string, show?: "behind") => {
    // A popout shows one note and takes no other behind it.
    if (id === undefined) return !show;
    const { layout } = useWorkbench.getState();
    const target = noteTarget(to);
    if (findPane(layout, targetKey(target))) return true;
    // At the tab limit the opening can wait for the preview tab to close; otherwise it was refused.
    return typeof openPane(layout, target, { place: "preview", show: !show }) !== "string";
  };
  const open = (to: string, heading: string | undefined, show?: "behind") => {
    if (to !== path) {
      if (show) onOpen(to, show);
      else onOpen(to);
    }
    if (heading && (to === path || taken(to, show))) requestPlace(to, { heading });
    else forgetPlace(to);
  };

  const follow = (link: NoteLink) => {
    const origin = shown.current;
    if (origin.path !== path) return;
    const devbox = link.kind === "md" ? readDevboxLink(link.href) : null;
    if (!devbox && !followable(link)) return;
    presses += 1;
    const press = presses;
    const stayed = startedHere();
    // Not whether this component is still drawn: a tab the user left is not, and its note still is.
    const current = () =>
      press === presses &&
      shown.current === origin &&
      (id === undefined || findPane(useWorkbench.getState().layout, targetKey(noteTarget(path)))?.id === id);
    const warn = (title: string) => useToasts.getState().push({ tone: "warn", title });
    if (devbox) {
      if (onOpenTarget) void openDevboxLink(client, devbox, onOpenTarget, current);
      else warn("주 창에서 열 수 있습니다.");
      return;
    }
    void resolveLink(client, path, link).then(
      (result) => {
        if (!current()) return;
        if (result.kind === "none") warn("링크가 가리키는 노트를 찾지 못했습니다.");
        else if (result.kind === "note") {
          const here = stayed();
          // A heading of this note must not scroll away from what the user went on to.
          if (here || result.path !== path) open(result.path, result.heading, here ? undefined : "behind");
        }
        // A dialog must not come up over what the user went on to.
        else if (stayed()) setCandidates({ from: path, paths: result.paths, heading: result.heading });
      },
      (failure) => {
        if (!current()) return;
        const e = failure instanceof RpcError ? failure : new RpcError("internal");
        warn(messageText(e.code, e.detail, e.diagnosticId));
      },
    );
  };

  const choice = candidates?.from === path && (
    <Choice
      paths={candidates.paths}
      onClose={() => setCandidates(undefined)}
      onChoose={(to) => {
        setCandidates(undefined);
        open(to, candidates.heading);
      }}
    />
  );
  return { follow, choice };
}
