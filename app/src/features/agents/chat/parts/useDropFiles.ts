import { type DragEvent, useState } from "react";
import { useRpc } from "../../../../rpc/RpcProvider";
import { type AgentTask, isChat } from "../../model";
import type { Feed } from "../feed";
import { useConversation } from "../useFeed";
import { addFiles } from "./upload";

export function useTakeFiles(task: AgentTask, feed: Feed) {
  const client = useRpc();
  const features = useConversation(feed, (chat) => chat.features);
  if (!isChat(task) || task.state === "closed" || !features) return;
  return (files: File[]) => addFiles(client, task, features, files);
}
export function useDropFiles(task: AgentTask, feed: Feed) {
  const take = useTakeFiles(task, feed);
  const [over, setOver] = useState<string>();
  function handle(event: DragEvent) {
    const data = event.dataTransfer;
    const target = event.target instanceof Element ? event.target : event.currentTarget;
    if (!data.types.includes("Files")) {
      // The window leaves links here to us too.
      if (
        data.types.includes("text/uri-list") &&
        !target.closest("textarea:read-write,input[type=text]:read-write,[contenteditable=true]")
      )
        event.preventDefault();
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const allowed = take && event.currentTarget.contains(target) && !target.closest('[data-card="waiting"]');
    data.dropEffect = allowed ? "copy" : "none";
    if (event.type === "drop") {
      setOver(undefined);
      if (allowed) take(Array.from(data.files));
    } else setOver(allowed ? task.id : undefined);
  }
  return {
    over: !!take && over === task.id,
    props: take
      ? {
          "data-file-drop": "",
          onDragEnterCapture: handle,
          onDragOverCapture: handle,
          onDropCapture: handle,
          onDragLeaveCapture: (event: DragEvent) => {
            if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget))
              setOver(undefined);
          },
        }
      : {},
  };
}
