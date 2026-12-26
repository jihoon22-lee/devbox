import type { CellValue, Field, ValueProblem } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";

export function sameValue(a: CellValue | null, b: CellValue | null) {
  if (!Array.isArray(a) || !Array.isArray(b)) return a === b;
  const left = new Set(a),
    right = new Set(b);
  return left.size === right.size && [...left].every((v) => right.has(v));
}
function invalid(kind: ValueProblem["kind"]) {
  return { problem: messageFor("notes.invalid_value", { problem: { kind } }).title };
}

function validDate(text: string) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text)) return false;
  const [year, month, day] = text.split("-").map(Number);
  if (!year || !month || !day) return false;
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  return day <= ([31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1] ?? 0);
}

export function readInput(field: Field, text: CellValue): { value: CellValue | null } | { problem: string } {
  if (!text.length) return { value: null };
  const known = (value: string) => field.options?.some((o) => o.value === value);
  if (field.type === "multi") {
    const values = [...new Set(Array.isArray(text) ? text : [text])];
    return values.every(known) ? { value: values } : invalid("option");
  }
  if (Array.isArray(text)) return invalid("shape");
  const value = text.replaceAll("\r\n", "\n");
  switch (field.type) {
    case "text":
    case "url":
      return Array.from(value).length > 1000 ? invalid("long") : { value };
    case "number":
      return value.length <= 64 && /^-?(?:0|[1-9]\d*)(?:\.\d+)?$/.test(value) ? { value } : invalid("number");
    case "date":
      return validDate(value) ? { value } : invalid("date");
    case "checkbox":
      return value === "true" || value === "false" ? { value } : invalid("checkbox");
    case "select":
    case "status":
      return known(value) ? { value } : invalid("option");
  }
}
