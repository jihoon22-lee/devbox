import type { Block } from "../model";
import {
  bool,
  detail,
  fields,
  finite,
  type Item,
  items,
  label,
  oneOf,
  progress,
  reference,
  requireShape,
  table,
  text,
  title,
} from "./values";

type Tone = Extract<Block, { kind: "callout" }>["tone"];
type Check = Extract<Block, { kind: "checks" }>["items"][number];

function tone(value: unknown, browser: boolean): Tone {
  if (value === undefined) return "neutral";
  if (browser && value === "ai") return "accent";
  return oneOf(value, ["neutral", "accent", "success", "warning", "danger"]);
}

function checklist(p: Item, browser: boolean): Block {
  fields(p, "title", "items");
  const rows = items(p.items, 50).map((raw) => {
    const row = browser ? fields(raw, "label", "checked", "detail", "id") : fields(raw, "label", "checked", "detail");
    if (row.id !== undefined) label(row.id, 128);
    const checked = browser && row.checked === undefined ? false : bool(row.checked);
    return { label: label(row.label), checked, ...detail(row) };
  });
  return { kind: "checklist", ...title(p), items: rows };
}

function checks(p: Item): Block {
  fields(p, "title", "items");
  const result = items(p.items, 50).map((raw) => {
    const row = fields(raw, "label", "status", "detail");
    const status = oneOf(row.status, ["passed", "failed", "blocked", "unknown", "skipped"]);
    return { label: label(row.label), status, ...detail(row) };
  });
  return { kind: "checks", ...title(p), items: result };
}

function comparison(p: Item): Block {
  fields(p, "title", "leftLabel", "rightLabel", "rows");
  const rows = items(p.rows, 40).map((raw) => {
    const row = fields(raw, "criterion", "left", "right", "winner");
    const sides = {
      criterion: label(row.criterion),
      left: text(row.left, 4096, true),
      right: text(row.right, 4096, true),
    };
    return row.winner === undefined ? sides : { ...sides, winner: oneOf(row.winner, ["left", "right", "tie"]) };
  });
  return { kind: "comparison", ...title(p), leftLabel: label(p.leftLabel), rightLabel: label(p.rightLabel), rows };
}

export function commonWidget(name: string, p: Item, browser: boolean): Block | null {
  switch (name) {
    case "Callout":
      fields(p, "title", "text", "tone");
      return { kind: "callout", ...title(p), text: text(p.text), tone: tone(p.tone, browser) };
    case "Checklist":
      return checklist(p, browser);
    case "Comparison":
      return comparison(p);
    default:
      if (browser) return null;
  }
  switch (name) {
    case "Title":
    case "Description":
    case "Emphasis":
      fields(p, "text");
      return {
        kind: "text",
        variant: name === "Title" ? "title" : name === "Emphasis" ? "emphasis" : "body",
        text: text(p.text),
      };
    case "Checks":
      return checks(p);
    case "Table":
      return table(fields(p, "title", "columns", "rows"), "devbox");
    case "Progress":
      return progress(fields(p, "label", "value", "max"));
    case "Reference":
      return reference(fields(p, "target", "value", "line"));
    default:
      return null;
  }
}

// Preserve a source's in-progress or waiting wording. These states never imply a passed check.
export function step(name: string, info: string | undefined, state: string): Check {
  const item = { label: name, ...(info === undefined ? {} : { detail: info }) };
  switch (state) {
    case "completed":
    case "done":
      return { ...item, status: "passed" };
    case "error":
      return { ...item, status: "failed" };
    case "blocked":
      return { ...item, status: "blocked" };
    default: {
      const prefix = state === "pending" ? "대기 중" : state === "current" ? "현재 단계" : "진행 중";
      return { label: name, detail: info ? prefix + " · " + info : prefix, status: "unknown" };
    }
  }
}

export function browserWidget(name: string, p: Item): Block | null {
  switch (name) {
    case "Badge":
      fields(p, "text", "tone");
      return { kind: "callout", text: label(p.text), tone: tone(p.tone, true) };
    case "DataTable":
      fields(p, "title", "columns", "rows", "searchable", "selectable");
      if (p.searchable !== undefined) bool(p.searchable);
      if (p.selectable !== undefined) requireShape(!bool(p.selectable));
      return table(p, "browser");
    case "ProgressBar": {
      fields(p, "label", "value", "max", "tone", "caption");
      tone(p.tone, true);
      const name = label(p.label);
      const caption = p.caption === undefined ? "" : " · " + label(p.caption);
      return progress({ label: name + caption, value: p.value, max: p.max === undefined ? 100 : p.max });
    }
    case "KeyValue": {
      fields(p, "items");
      const rows = items(p.items, 50).map((raw) => {
        const item = fields(raw, "label", "value", "mono");
        if (item.mono !== undefined) bool(item.mono);
        const value =
          typeof item.value === "number"
            ? String(finite(item.value))
            : typeof item.value === "boolean"
              ? String(item.value)
              : text(item.value, 4096, true);
        return [label(item.label), value];
      });
      return { kind: "table", columns: ["항목", "값"], rows };
    }
    case "StepList": {
      fields(p, "title", "steps");
      const rows = items(p.steps, 50).map((raw) => {
        const item = fields(raw, "label", "detail", "status");
        const status =
          item.status === undefined ? "pending" : oneOf(item.status, ["pending", "running", "completed", "error"]);
        return step(label(item.label), detail(item).detail, status);
      });
      return { kind: "checks", ...title(p), items: rows };
    }
    default:
      return commonWidget(name, p, true);
  }
}
