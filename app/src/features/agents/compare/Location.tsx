import { useEffect, useState } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { CodeView } from "../../../ui/code/deferredCode";
import { shown } from "../chat/unseen";
import { hashOf } from "../quotes/quote";
import s from "./Compare.module.css";

export type Jump = { id: string; title: string; expect: string; path: string; line: number; digest: string };

export function Location({ jump, close }: { jump: Jump; close(): void }) {
  const { client } = useRpcSession();
  const { id, expect, path, line, title, digest } = jump;
  const [body, show] = useState<string | null>();
  useEffect(() => {
    const request = new AbortController();
    const { signal } = request;
    const read = async () => {
      if (
        !/^[a-f0-9]{64}$/.test(digest) ||
        !Number.isSafeInteger(line) ||
        line < 1 ||
        path.includes("\\") ||
        path.includes(":") ||
        path.split("/").some((part) => !part || part.startsWith("."))
      )
        throw new Error("다른 위치입니다.");
      const view = await client.call("folders.open", { task: id }, { signal });
      const file = await client.call("folders.read", { view: view.id, path }, { signal });
      if (
        file.unreadable ||
        file.text == null ||
        line > file.text.split("\n").length ||
        (await hashOf(file.text)) !== digest
      )
        throw new Error("파일을 확인하지 못했습니다.");
      const fresh = await client.call("agents.compare", { ids: [id] }, { signal });
      if (fresh.items.length !== 1 || fresh.items[0]?.id !== id || fresh.items[0].expect !== expect)
        throw new Error("작업 폴더에서 변경이 있습니다.");
      if (!signal.aborted) show(file.text);
    };
    void read().catch(() => {
      if (!signal.aborted) show(null);
    });
    return () => request.abort();
  }, [client, id, expect, path, line, digest]);
  return (
    <Dialog
      title="심볼 위치"
      width={860}
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={<Button onClick={close}>닫기</Button>}
    >
      <div className={s.stack}>
        <p>
          {shown(title)} · {shown(path)} · {line}줄
        </p>
        {body === undefined ? (
          <p role="status">파일을 읽는 중…</p>
        ) : body === null ? (
          <p role="alert">작업이나 파일 위치를 확인하지 못했습니다. 다시 비교하세요.</p>
        ) : (
          <div className={s.source}>
            <CodeView
              readOnly
              value={body}
              language={path.slice(path.lastIndexOf("/") + 1)}
              ariaLabel={path}
              reveal={{ line, version: 1 }}
            />
          </div>
        )}
      </div>
    </Dialog>
  );
}
