import { useEffect, useState } from "react";
import { useKept, useKeptRef } from "../../../workbench/kept";
import type { ToolId } from "./catalog";
import { setToolScope } from "./frame/toolState";
import { TransformInputContext, useTransformHandoff } from "./handoff";
import { recentTools, rememberTool } from "./recent";
import { TOOLS } from "./registry";
import { ToolPicker } from "./ToolPicker";
import s from "./Transforms.module.css";
export function TransformsPage({ toolId, onSelect }: { toolId?: string; onSelect: (id: ToolId) => void }) {
  const pending = useTransformHandoff((state) => state.pending);
  // Kept: the tool's key carries its number, and without it the tool would start over.
  const [received, setReceived] = useKept("transforms.received", () => pending);
  useEffect(() => {
    if (!pending) return;
    setReceived(pending);
    if (useTransformHandoff.getState().pending?.id === pending.id) {
      useTransformHandoff.setState({ pending: null });
    }
  }, [pending, setReceived]);
  const tool = TOOLS.find((t) => t.id === toolId) ?? TOOLS[0]!;
  const previousTool = useKeptRef("transforms.tool", tool.id);
  useEffect(() => {
    if (previousTool.current === tool.id) return;
    previousTool.current = tool.id;
    if (received?.toolId !== tool.id) setReceived(null);
  }, [tool.id, received, previousTool, setReceived]);
  const Active = tool.component;
  const given = received?.toolId === tool.id ? received : null;
  const scope = `${tool.id}:${given?.id ?? ""}`;
  setToolScope(scope);
  const [recent, setRecent] = useState(recentTools);
  useEffect(() => {
    setRecent(rememberTool(tool.id));
  }, [tool.id]);
  return (
    <section className={s.page} aria-label="변환 도구">
      <ToolPicker
        selected={tool.id}
        recent={recent}
        onSelect={(id) => {
          setReceived(null);
          onSelect(id);
        }}
      />
      <h2>
        {tool.group} · {tool.name}
      </h2>
      <p className="tool-local-note">입력과 결과는 이 화면의 메모리에서만 처리합니다. 최근 도구 이름만 저장합니다.</p>
      <TransformInputContext.Provider value={given}>
        {received?.toolId === tool.id && tool.id === "uuid" && (
          <label>
            전달받은 UUID
            <textarea aria-label="전달받은 UUID" value={received.text} readOnly />
          </label>
        )}
        <Active key={scope} />
      </TransformInputContext.Provider>
    </section>
  );
}
