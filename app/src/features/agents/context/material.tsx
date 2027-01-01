import type { ContextSource } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";
import s from "./Context.module.css";
import { bytes, nameOf } from "./model";
import type { ReviewedSource } from "./sources";

const statusWords = {
  unknown: "현재 상태 확인 불가",
  changed: "원본이 바뀜",
  gone: "원본을 읽을 수 없음",
  current: "선택 범위 일치",
};
export function Material({ source, review }: { source: ContextSource; review?: ReviewedSource }) {
  return (
    <details className={s.details}>
      <summary>
        {nameOf(source)} · {bytes(source.excerpt).toLocaleString("ko")}바이트
        {source.masked ? ` · 가린 곳 ${source.masked}개` : ""}
        {review && <span> · {statusWords[review.status]}</span>}
      </summary>
      {source.projectId && <div>출처 프로젝트 {shown(source.projectId)}</div>}
      {source.task && <div>출처 작업 {shown(source.task)}</div>}
      <pre>{source.excerpt}</pre>
    </details>
  );
}
export function Preview({
  rows,
  text,
  projectId,
}: {
  rows: ReviewedSource[];
  text: string;
  projectId?: string | null;
}) {
  return (
    <>
      <p>
        읽기용 참고 자료 {rows.length}개 · 전달할 글 {bytes(text).toLocaleString("ko")}바이트 · 가린 곳{" "}
        {rows.reduce((n, r) => n + (r.source.masked ?? 0), 0)}개
      </p>
      {rows.some(({ source }) => source.projectId && source.projectId !== projectId) && (
        <p role="alert">다른 프로젝트의 자료가 포함되어 있습니다. 출처와 받는 작업을 확인하세요.</p>
      )}
      {rows.some((r) => r.status !== "current") && (
        <p>현재 상태와 일치하지 않거나 확인할 수 없는 자료는 선택한 시점의 내용을 사용합니다.</p>
      )}
      {rows.map((r, i) => (
        <Material key={i} source={r.source} review={r} />
      ))}
      <details className={s.details}>
        <summary>실제 전달할 글 보기</summary>
        <pre>{text}</pre>
      </details>
      <p>저장된 비밀 값과 알려진 토큰을 가렸습니다. 실행할 명령과 읽기용 자료를 구분해 확인하세요.</p>
    </>
  );
}
