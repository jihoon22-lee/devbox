import { createContext, useContext, useEffect, useState } from "react";
import { ToolOutput, ToolTextArea } from "../frame";
import { useToolState } from "../frame/toolState";
import { diff } from "../lib/browser";
import type { DiffHunk } from "../lib/browserTypes";

export const DiffDraftContext = createContext<{
  a: string;
  b: string;
  setA: (value: string) => void;
  setB: (value: string) => void;
} | null>(null);

/** 라인 단위 diff를 두 컬럼으로 표시하는 도구 */
export function DiffTool() {
  const shared = useContext(DiffDraftContext);
  const [localA, setLocalA] = useToolState("a", "");
  const [localB, setLocalB] = useToolState("b", "");
  const a = shared?.a ?? localA,
    b = shared?.b ?? localB;
  const setA = shared?.setA ?? setLocalA,
    setB = shared?.setB ?? setLocalB;
  const [hunks, setHunks] = useState<DiffHunk[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setHunks([]);
    setError(null);
    void diff(a, b)
      .then((h) => {
        if (!cancelled) setHunks(h);
      })
      .catch(() => {
        if (!cancelled) setError("차이를 계산하지 못했습니다. 입력 크기를 확인해 주세요.");
      });
    return () => {
      cancelled = true;
    };
  }, [a, b]);

  const aLines = a.split("\n");
  const bLines = b.split("\n");

  const renderColumn = (lines: string[], side: "old" | "new") => {
    return hunks.map((h, i) => {
      const start = side === "old" ? h.old_start : h.new_start;
      const end = side === "old" ? h.old_end : h.new_end;
      if (h.kind === 0) {
        return lines.slice(start, end).map((ln, j) => (
          <div key={`${i}-${j}`} className="diff-line diff-eq">
            {ln || " "}
          </div>
        ));
      }
      // kind 1(insert)은 new에만, kind 2(delete)는 old에만 해당 라인이 실제로 있음
      if (side === "old") {
        if (h.kind === 2) {
          return lines.slice(start, end).map((ln, j) => (
            <div key={`${i}-${j}`} className="diff-line diff-del">
              {ln || " "}
            </div>
          ));
        }
        return Array.from({ length: h.new_end - h.new_start }, (_, j) => (
          <div key={`${i}-${j}`} className="diff-line diff-gap" />
        ));
      }
      // new side
      if (h.kind === 1) {
        return lines.slice(start, end).map((ln, j) => (
          <div key={`${i}-${j}`} className="diff-line diff-add">
            {ln || " "}
          </div>
        ));
      }
      return Array.from({ length: h.old_end - h.old_start }, (_, j) => (
        <div key={`${i}-${j}`} className="diff-line diff-gap" />
      ));
    });
  };

  return (
    <div className="tool">
      <div className="io-grid">
        <div className="io-col">
          <div className="io-label">이전 버전</div>
          <ToolTextArea
            aria-label="이전 버전 입력"
            className="io-input"
            rows={10}
            value={a}
            onValueChange={setA}
            spellCheck={false}
          />
        </div>
        <div className="io-col">
          <div className="io-label">새 버전</div>
          <ToolTextArea
            aria-label="새 버전 입력"
            className="io-input"
            rows={10}
            value={b}
            onValueChange={setB}
            spellCheck={false}
          />
        </div>
      </div>
      {error && (
        <div className="error-inline" role="alert">
          {error}
        </div>
      )}
      <div className="io-grid diff-view">
        <ToolOutput
          asDiv
          className="io-col"
          value={a}
          ariaLabel="이전 버전 차이 결과"
          downloadName="dev-toolbox-diff-old.txt"
        >
          {renderColumn(aLines, "old")}
        </ToolOutput>
        <ToolOutput
          asDiv
          className="io-col"
          value={b}
          ariaLabel="새 버전 차이 결과"
          downloadName="dev-toolbox-diff-new.txt"
        >
          {renderColumn(bLines, "new")}
        </ToolOutput>
      </div>
    </div>
  );
}
