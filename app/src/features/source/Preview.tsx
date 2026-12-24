import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DocKey, SourcePreview } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { inTurn } from "../notes/inTurn";
import { RenderedPreview } from "../notes/RenderedPreview";
import { openFile } from "./openFile";
import { previewLink, svgBlob } from "./previewHelpers";
import s from "./source.module.css";

export function Preview({ docKey, text }: { docKey: DocKey; text: string }) {
  const { client, state } = useRpcSession();
  const [result, setResult] = useState<{ root: string; path: string; text: string; rendered: SourcePreview }>();
  const [error, setError] = useState<string>();
  const newest = useRef(text);
  const turn = useRef<ReturnType<typeof inTurn>>(undefined);
  useLayoutEffect(() => {
    newest.current = text;
  }, [text]);
  useEffect(() => {
    if (state !== "ready") return;
    let live = true;
    const key = { root: docKey.root, path: docKey.path };
    turn.current = inTurn(250, () => {
      const text = newest.current;
      return client.call("files.preview", { key, text }).then(
        (rendered) => {
          if (live) setResult({ ...key, text, rendered });
        },
        () => {
          if (live && text === newest.current) setError("미리보기를 불러오지 못했습니다.");
        },
      );
    });
    return () => {
      live = false;
      turn.current?.stop();
      turn.current = undefined;
    };
  }, [client, state, docKey.root, docKey.path]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each of these asks for another drawing.
  useEffect(() => {
    setError(undefined);
    turn.current?.changed();
  }, [client, state, docKey.root, docKey.path, text]);
  const current =
    result?.root === docKey.root && result.path === docKey.path && result.text === text ? result.rendered : undefined;
  const follow = (href: string) => {
    const target = previewLink(docKey, href);
    if (target) openFile(target);
  };
  if (current?.kind === "svg") return <SvgPreview text={current.text} />;
  return (
    <RenderedPreview
      result={current?.kind === "markdown" ? current.rendered : undefined}
      error={error}
      onLink={follow}
    />
  );
}
function SvgPreview({ text }: { text: string }) {
  const [url, setUrl] = useState<string>();
  const [error, setError] = useState(false);
  useEffect(() => {
    let owned: string | undefined;
    try {
      owned = URL.createObjectURL(svgBlob(text));
      setUrl(owned);
      setError(false);
    } catch {
      setError(true);
      setUrl(undefined);
    }
    return () => {
      if (owned) URL.revokeObjectURL(owned);
    };
  }, [text]);
  return (
    <section aria-label="미리보기" className={s.svgPreview}>
      {error ? <p role="alert">SVG를 표시할 수 없습니다.</p> : url && <img src={url} alt="SVG 미리보기" />}
    </section>
  );
}
