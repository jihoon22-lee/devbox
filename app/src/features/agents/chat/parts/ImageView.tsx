import { type ReactNode, useEffect, useRef, useState } from "react";
import type { ChatImage } from "../../../../rpc/gen/rpc";
import { useRpcSession } from "../../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../../ui";
import { PassingButton } from "../toComposer";
import { shown } from "../unseen";
import { fileName } from "./fileKind";
import s from "./Parts.module.css";
import { useParts } from "./parts";

type Props = { task: string; image: string; meta?: ChatImage; url?: string; draft?: boolean; restore?: boolean };
export function ImageView({ task, image, meta, url, draft, restore }: Props): ReactNode {
  const { client, state } = useRpcSession();
  // The same keyed thumbnail survives the last piece. Closing it releases the data URL.
  const [picked] = useState(url);
  const [loaded, setLoaded] = useState<{ name: string; url: string; size: number }>();
  const [failed, setFailed] = useState(false);
  const [attempt, retry] = useState(0);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState(typeof IntersectionObserver === "undefined");
  useEffect(() => {
    if (visible || !root.current) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) setVisible(true);
    });
    observer.observe(root.current);
    return () => observer.disconnect();
  }, [visible]);
  const read = draft && !meta?.size ? restore : visible;
  const inView = useRef(visible);
  inView.current = visible;
  // biome-ignore lint/correctness/useExhaustiveDependencies: A press reads this image again.
  useEffect(() => {
    if (!read || picked || loaded || state !== "ready") return;
    let live = true;
    setFailed(false);
    void client.call("agents.attachment", { id: task, image }).then(
      ({ image: info, data }) => {
        if (!live) return;
        if (info.id !== image || !/^image\/(png|gif|jpeg|webp)$/.test(info.mime)) return setFailed(true);
        if (inView.current) setLoaded({ name: info.name, size: info.size, url: `data:${info.mime};base64,${data}` });
        if (draft && !meta?.size)
          useParts
            .getState()
            .change(task, (now) => ({ ...now, images: now.images.map((i) => (i.id === image ? info : i)) }));
      },
      () => {
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [client, state, read, task, image, picked, loaded, attempt, draft, meta?.size]);
  const src = picked ?? loaded?.url;
  const name = shown(fileName(loaded?.name ?? meta?.name ?? "그림"));
  const size = loaded?.size ?? meta?.size;
  return (
    <span ref={root} className={s.image}>
      {src && (
        <button className={s.thumb} type="button" onClick={() => setOpen(true)}>
          <img src={src} alt={name} width="64" height="64" draggable={false} />
        </button>
      )}
      <span>
        {name}
        {draft && !!size && ` · ${size.toLocaleString("ko-KR")} B`}
      </span>
      {failed && (
        <>
          그림을 읽지 못했습니다.
          <Button size="sm" onClick={() => retry((n) => n + 1)}>
            다시 시도
          </Button>
        </>
      )}
      {open && (
        <Dialog
          open
          onOpenChange={setOpen}
          title={name}
          width={900}
          footer={<Button onClick={() => setOpen(false)}>닫기</Button>}
        >
          <img className={s.large} src={src} alt={name} />
        </Dialog>
      )}
    </span>
  );
}

/** Queued instructions carry IDs. A sent row knows the names as well. */
export function Images({
  task,
  images,
  remove,
  off,
}: {
  task: string;
  images?: (string | ChatImage)[];
  remove?: (at: number) => void;
  off?: boolean;
}) {
  return images?.map((each, at) => {
    const image = typeof each === "string" ? each : each.id;
    return (
      <div className={s.item} key={`${task}/${image}/${at}`} data-image={image}>
        <ImageView task={task} image={image} meta={typeof each === "string" ? undefined : each} />
        {remove && (
          <PassingButton size="sm" off={off} onMouseDown={(event) => event.preventDefault()} onClick={() => remove(at)}>
            빼기
          </PassingButton>
        )}
      </div>
    );
  });
}
