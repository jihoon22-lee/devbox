import type { ReactNode } from "react";
import { Badge, Button } from "../../../ui";
import { shown } from "../chat/unseen";
import { Field } from "./Fields";
import type { Block, StructuredResult } from "./model";
import s from "./Surface.module.css";
import { type Edit, type Edits, field } from "./selection";

export type Reference = Extract<Block, { kind: "reference" }>;
const targets = { task: "작업", file: "파일", run: "실행" };
const checks = {
  passed: ["ok", "통과"],
  failed: ["danger", "실패"],
  blocked: ["warn", "진행 불가"],
  unknown: ["neutral", "확인 불가"],
  skipped: ["neutral", "건너뜀"],
} as const;

function Table({ block }: { block: Extract<Block, { kind: "table" | "comparison" }> }) {
  const columns = block.kind === "table" ? block.columns : ["항목", block.leftLabel, block.rightLabel];
  const rows = block.kind === "table" ? block.rows : block.rows.map((r) => [r.criterion, r.left, r.right]);
  return (
    <div className={s.table}>
      <table>
        <caption>{block.title ?? (block.kind === "table" ? "표" : "비교")}</caption>
        <thead>
          <tr>
            {columns.map((col, index) => (
              <th key={index} scope="col">
                {col}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, index) => {
            const winner = block.kind === "comparison" ? block.rows[index]?.winner : undefined;
            return (
              <tr key={index}>
                {row.map((cell, i) => (
                  <td key={i}>
                    {cell}
                    {((winner === "left" && i === 1) || (winner === "right" && i === 2)) && (
                      <Badge tone="info">추천</Badge>
                    )}
                    {winner === "tie" && i === 0 && <Badge>동일</Badge>}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

// All text is data. Agents may neither set element names, URLs or styles nor attach event handlers.
export function SurfaceView({
  surface,
  edits,
  change,
  preview,
  navigate,
}: {
  surface: StructuredResult;
  edits: Edits;
  change: (id: string, next: Edit) => void;
  preview?: (event: string) => void;
  navigate?: (ref: Reference) => void;
}) {
  const show = (id: string): ReactNode => {
    const block = surface.nodes.get(id);
    if (!block) return null;
    if (field(block))
      return <Field block={block} edit={edits.get(id)} change={(next) => change(id, next)} canDraft={!!preview} />;
    switch (block.kind) {
      case "row":
      case "column":
        return (
          <div className={block.kind === "row" ? s.row : s.stack}>
            {block.children.map((child) => (
              <div key={child}>{show(child)}</div>
            ))}
          </div>
        );
      case "list":
        return (
          <ul className={s.list}>
            {block.children.map((child) => (
              <li key={child}>{show(child)}</li>
            ))}
          </ul>
        );
      case "text":
        if (block.variant === "title") return <h3>{block.text}</h3>;
        if (block.variant === "heading") return <h4>{block.text}</h4>;
        if (block.variant === "emphasis") return <strong>{block.text}</strong>;
        return <p className={block.variant === "caption" ? s.muted : s.text}>{block.text}</p>;
      case "callout":
        return (
          <aside className={s.callout} data-level={block.tone}>
            {block.title && <strong>{block.title}</strong>}
            <p>{block.text}</p>
          </aside>
        );
      case "table":
      case "comparison":
        return <Table block={block} />;
      case "progress":
        return (
          <label className={s.progress}>
            {block.label}{" "}
            <span>
              {block.value} / {block.max}
            </span>
            <progress value={block.value} max={block.max} />
          </label>
        );
      case "checklist":
      case "checks":
        return (
          <div className={s.stack}>
            {block.title && <h4>{block.title}</h4>}
            {block.items.map((item, index) => {
              const [tone, text] =
                "status" in item
                  ? checks[item.status]
                  : item.checked
                    ? (["ok", "완료"] as const)
                    : (["neutral", "미완료"] as const);
              return (
                <div className={s.result} key={index}>
                  <Badge tone={tone}>{text}</Badge>
                  <div>
                    {item.label}
                    {item.detail && <p className={s.muted}>{item.detail}</p>}
                  </div>
                </div>
              );
            })}
          </div>
        );
      case "button": {
        const label = surface.nodes.get(block.child);
        if (label?.kind !== "text") return null;
        return (
          <Button disabled={!preview} onClick={() => preview?.(block.event)}>
            {shown(label.text)} · 초안 미리 보기
          </Button>
        );
      }
      case "reference":
        return (
          <Button variant="ghost" size="sm" disabled={!navigate} onClick={() => navigate?.(block)}>
            {targets[block.target]} 열기 · {shown(block.value)}
            {block.line !== undefined ? " · " + block.line + "행" : ""}
          </Button>
        );
    }
  };
  return <div className={s.content}>{show("root")}</div>;
}
