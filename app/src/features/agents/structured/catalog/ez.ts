import type { Block } from "../model";
import { step } from "./display";
import {
  bool,
  choice,
  detail,
  fields,
  finite,
  type Item,
  items,
  label,
  object,
  oneOf,
  progress,
  reference,
  requireShape,
  safeKey,
  table,
  text,
} from "./values";

function ezChoice(p: Item): Block {
  fields(p, "field", "label", "options", "type", "value");
  const field = label(p.field, 64);
  requireShape(safeKey(field) && /^[A-Za-z][A-Za-z0-9_-]{0,63}$/.test(field));
  const name = label(p.label, 240);
  const value = text(p.value, 8192, true);
  const type = oneOf(p.type, ["radio", "select", "multiselect", "checkbox", "textarea"]);
  if (type === "checkbox" || type === "textarea") {
    items(p.options, 0, 0);
    if (type === "textarea") return { kind: "input", label: name, value, multiline: true };
    return { kind: "checkbox", label: name, value: oneOf(value, ["true", "false"]) === "true" };
  }
  const multiple = type === "multiselect";
  const options = items(p.options, 12).map((item) => {
    const option = label(item, 240);
    if (multiple) requireShape(!option.includes(",") && option.trim() === option);
    return { label: option, value: option };
  });
  const selected = value === "" ? [] : multiple ? value.split(",").map((part) => part.trim()) : [value];
  return choice(name, options, selected, multiple);
}

const tones = { neutral: "neutral", good: "success", warn: "warning", bad: "danger", info: "accent" } as const;

/** ez-code's generated panel contains bound surfaceBlock objects, not A2UI child components. */
function display(raw: unknown): Block | null {
  const { kind, label: name, tone: rawTone, ...data } = object(raw);
  const title = label(name, 240);
  const tone = rawTone === undefined ? "neutral" : tones[oneOf(rawTone, ["neutral", "good", "warn", "bad", "info"])];
  switch (kind) {
    case "heading":
    case "text":
    case "markdown":
    case "status":
    case "metric":
    case "badge":
    case "card":
    case "tool": {
      fields(data, "text");
      const body = data.text === undefined ? "" : text(data.text, 8192, true);
      if (kind === "heading") return { kind: "text", text: body ? title + "\n" + body : title, variant: "heading" };
      return body ? { kind: "callout", title, text: body, tone } : { kind: "callout", text: title, tone };
    }
    case "comparison": {
      fields(data, "points");
      const rows = items(data.points, 24).map((raw) => {
        const point = fields(raw, "label", "value");
        const number = finite(point.value);
        requireShape(number >= 0 && number <= 1e12);
        return [label(point.label, 240), String(number)];
      });
      return { kind: "table", title, columns: ["항목", "값"], rows };
    }
    case "progress":
      fields(data, "value");
      return progress({ label: title, value: data.value, max: 100 });
    case "checklist": {
      fields(data, "items");
      const rows = items(data.items, 24).map((raw) => {
        const item = fields(raw, "label", "done");
        return { label: label(item.label, 240), checked: bool(item.done) };
      });
      return { kind: "checklist", title, items: rows };
    }
    case "workflow": {
      fields(data, "steps", "text");
      if (data.steps === undefined) return { kind: "callout", title, tone, text: text(data.text, 4096) };
      const extra = data.text === undefined ? "" : text(data.text, 4096, true);
      const rows = items(data.steps, 24).map((raw) => {
        const item = fields(raw, "title", "detail", "status");
        const status =
          item.status === undefined
            ? "pending"
            : oneOf(item.status, ["done", "current", "running", "blocked", "pending"]);
        return step(label(item.title, 240), detail(item).detail, status);
      });
      return { kind: "checks", title: extra ? title + " · " + extra : title, items: rows };
    }
    case "file":
      fields(data, "path", "line");
      return reference({ target: "file", value: data.path, line: data.line });
    default:
      return null;
  }
}

export function ezWidget(name: string, p: Item): Block | null {
  switch (name) {
    case "EzTable":
      return table(fields(p, "columns", "rows"), "ez");
    case "EzChoice":
      return ezChoice(p);
    case "EzDisplay":
      return display(fields(p, "block").block);
    default:
      return null;
  }
}
