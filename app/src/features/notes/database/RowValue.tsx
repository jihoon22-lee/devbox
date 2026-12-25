import { type KeyboardEvent, useLayoutEffect, useRef, useState } from "react";
import type { CellValue, Field, Row, ShownDatabase } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { OptionList } from "./OptionList";
import { changeValue, valueName } from "./rowChanges";
import { cellReason } from "./texts";

interface Props {
  field: Field;
  row: Row;
  database: ShownDatabase;
  pending: boolean;
  reload(): Promise<unknown>;
  onSource(line: number): void;
  hold(on: boolean): void;
}

function problem(field: Field, text: string) {
  if (!text) return;
  if (Array.from(text).length > 1000) return "1,000자까지 적을 수 있습니다.";
  if (
    field.type === "number" &&
    (text.length > 64 || !/^-?(0|[1-9][0-9]*)(\.[0-9]+)?$/.test(text) || !Number.isFinite(Number(text)))
  )
    return "숫자만 적을 수 있습니다. 예: 12, -3.5";
  if (field.type === "date" && !/^\d{4}-\d{2}-\d{2}$/.test(text)) return "날짜(YYYY-MM-DD)가 아닙니다.";
}

type Draft = string | string[];
function Entry({
  field,
  initial,
  label,
  finish,
  invalid,
}: {
  field: Field;
  initial: Draft;
  label: string;
  finish(value?: CellValue | null, tab?: number): void;
  invalid(value: string): void;
}) {
  const [draft, set] = useState(initial);
  const latest = useRef(initial);
  const dirty = useRef(false);
  const done = useRef(false);
  const composing = useRef(false);
  const pressed = useRef("");
  const error = typeof draft === "string" ? problem(field, draft) : undefined;
  const commit = (cancel = false, tab = 0) => {
    if (done.current) return;
    done.current = true;
    const value = latest.current;
    if (cancel || !dirty.current) finish(undefined, tab);
    else if (typeof value === "string" && problem(field, value)) invalid(value);
    else finish(value.length ? value : null, tab);
  };
  const flush = useRef(commit);
  useLayoutEffect(() => {
    flush.current = commit;
  });
  useLayoutEffect(
    () => () => {
      if (dirty.current) flush.current();
    },
    [],
  );
  const change = (value: Draft) => {
    dirty.current = true;
    latest.current = value;
    set(value);
  };
  const key = (e: KeyboardEvent) => {
    if (composing.current || e.nativeEvent.isComposing || e.keyCode === 229) {
      pressed.current = e.code;
      return;
    }
    if (pressed.current && pressed.current === e.code) return;
    if (e.key === "Escape" || e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
      e.preventDefault();
      if (e.key === "Enter" && error) return;
      commit(e.key === "Escape", e.key === "Tab" ? (e.shiftKey ? -1 : 1) : 0);
    }
  };
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    box.current?.querySelector<HTMLElement>("textarea,input,button")?.focus();
  }, []);
  return (
    <div
      ref={box}
      role="group"
      aria-label={label}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={key}
      onKeyUp={() => {
        pressed.current = "";
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) commit();
      }}
    >
      {Array.isArray(draft) ? (
        <>
          {[...new Set([...(field.options ?? []).map((o) => o.value), ...draft])].map((value) => (
            <label key={value}>
              <input
                type="checkbox"
                checked={draft.includes(value)}
                onChange={(e) => change(e.target.checked ? [...draft, value] : draft.filter((v) => v !== value))}
              />
              {valueName(field, value)}
            </label>
          ))}
          <button type="button" onClick={() => commit()}>
            적용
          </button>
        </>
      ) : field.type === "text" || field.type === "url" ? (
        <textarea
          aria-label={label}
          rows={Math.min(8, draft.split("\n").length)}
          value={draft}
          onChange={(e) => change(e.target.value)}
        />
      ) : (
        <input
          aria-label={label}
          type={field.type === "date" ? "date" : "text"}
          inputMode={field.type === "number" ? "decimal" : undefined}
          value={draft}
          onChange={(e) => change(e.target.value)}
        />
      )}
      {error && <div role="alert">{error}</div>}
    </div>
  );
}

export function RowValue({ field, row, database, pending, reload, onSource, hold }: Props) {
  const { client, state } = useRpcSession();
  const button = useRef<HTMLButtonElement>(null);
  const cell = Object.hasOwn(row.cells, field.key) ? row.cells[field.key] : undefined;
  const was = cell?.value ?? null;
  const issue = cell?.issue;
  const label = visible(field.name);
  const [mode, show] = useState<"issue" | DOMRect>();
  const [typed, keep] = useKept<string | undefined>(
    "row-invalid:" + JSON.stringify([database.id, row.path, row.id, field.key]),
    undefined,
  );
  const blocked = pending || state !== "ready";
  const finish = (value?: CellValue | null, tab = 0) => {
    if (value !== undefined) {
      keep(undefined);
      if (JSON.stringify(was) !== JSON.stringify(value))
        void changeValue(
          client,
          { database, field, was, value, title: row.title, path: row.path, row: row.id },
          reload,
        );
    }
    show(undefined);
    hold(false);
    if (button.current?.parentElement?.contains(document.activeElement) || mode instanceof DOMRect) {
      const buttons = Array.from(
        button.current?.closest("dl")?.querySelectorAll<HTMLElement>("[data-row-value]") ?? [],
      );
      const target = buttons[buttons.indexOf(button.current!) + tab] ?? button.current;
      target?.focus();
    }
  };
  const edit = (replace = false) => {
    if (blocked || !button.current) return;
    if (issue && !replace) show("issue");
    else if (field.type === "checkbox") {
      finish(was === "true" ? "false" : "true");
      return;
    } else show(button.current.getBoundingClientRect());
    hold(true);
  };
  const selected = field.type === "select" || field.type === "status";
  const initial =
    field.type === "multi"
      ? Array.isArray(was)
        ? was
        : []
      : (typed ?? (!issue && typeof was === "string" ? was : ""));
  return (
    <>
      <button
        ref={button}
        data-row-value=""
        type="button"
        aria-disabled={blocked}
        aria-label={label + " " + (issue ? "확인 필요" : valueName(field, was))}
        onClick={() => edit()}
        onKeyDown={(e) => {
          if (blocked || e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "F2") {
            e.preventDefault();
            edit();
          }
          if (!issue && (e.key === "Backspace" || e.key === "Delete")) {
            e.preventDefault();
            finish(null);
          }
        }}
      >
        {issue ? "확인 필요" : valueName(field, was)}
      </button>
      {mode === "issue" && issue ? (
        <div>
          {visible(issue.kind === "unread" ? issue.raw : Array.isArray(was) ? was.join(", ") : (was ?? ""))}{" "}
          {cellReason(issue, field.type)}
          {issue.kind === "unknown" && issue.suggest && (
            <button type="button" onClick={() => finish(issue.suggest)}>
              ‘{valueName(field, issue.suggest)}’으로 고치기
            </button>
          )}
          {issue.kind !== "unread" && issue.kind !== "long" && (
            <button type="button" onClick={() => edit(true)}>
              다른 값으로 고치기
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              finish();
              onSource(issue.kind === "unread" ? issue.line : 1);
            }}
          >
            원문에서 열기
          </button>
          <button type="button" onClick={() => finish()}>
            취소
          </button>
        </div>
      ) : mode && mode !== "issue" ? (
        selected ? (
          <OptionList
            label={label}
            field={field}
            value={typeof was === "string" ? was : null}
            at={mode}
            onClose={() => finish()}
            onChoose={(value) => finish(value)}
          />
        ) : (
          <Entry
            field={field}
            initial={initial}
            label={label}
            finish={finish}
            invalid={(value) => {
              keep(value);
              finish();
            }}
          />
        )
      ) : null}
      {!mode && typed !== undefined && (
        <div role="alert">
          ‘{visible(typed)}’ {problem(field, typed)}
          <button type="button" onClick={() => edit(true)}>
            다시 고치기
          </button>
          <button type="button" onClick={() => keep(undefined)}>
            버리기
          </button>
        </div>
      )}
    </>
  );
}
