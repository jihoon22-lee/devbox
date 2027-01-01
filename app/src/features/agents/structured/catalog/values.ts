import type { Block } from "../model";

export type Item = Record<string, unknown>;
export type Choice = Extract<Block, { kind: "choice" }>;
type Reference = Extract<Block, { kind: "reference" }>;
export const safeKey = (key: string) =>
  !["constructor", "prototype", "__proto__"].includes(key.toLowerCase()) && !key.startsWith("@");

export function requireShape(valid: unknown): asserts valid {
  if (!valid) throw new Error("Unsupported catalog value");
}

function plain(value: unknown): value is Item {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === null || prototype === Object.prototype;
}

// Narrow to JSON objects, including the parser's null-prototype maps. Do not invoke accessors.
export function object(value: unknown): Item {
  requireShape(plain(value));
  for (const key of Reflect.ownKeys(value)) {
    const field = Object.getOwnPropertyDescriptor(value, key);
    requireShape(
      typeof key === "string" && safeKey(key) && field?.enumerable && "value" in field && field.value !== undefined,
    );
  }
  return value;
}

export function fields(value: unknown, ...keys: string[]): Item {
  const record = object(value);
  requireShape(Object.keys(record).every((key) => keys.includes(key)));
  return record;
}

export function items(value: unknown, max: number, min = 1): unknown[] {
  requireShape(Array.isArray(value) && value.length >= min && value.length <= max);
  requireShape(Object.keys(value).length === value.length);
  return value;
}

export function oneOf<const T extends string>(value: unknown, allowed: readonly T[]): T {
  const found = allowed.find((item) => item === value);
  requireShape(found !== undefined);
  return found;
}

export function bool(value: unknown): boolean {
  requireShape(typeof value === "boolean");
  return value;
}

export function finite(value: unknown): number {
  requireShape(typeof value === "number" && Number.isFinite(value));
  return value;
}

const utf8 = new TextEncoder();
export function text(value: unknown, max = 16_384, empty = false): string {
  requireShape(
    typeof value === "string" &&
      (empty || value.trim().length > 0) &&
      value.length <= max &&
      utf8.encode(value).length <= max,
  );
  requireShape(
    !/\p{Cc}/u.test(value.replaceAll(/[\n\r\t]/g, "")) && !/[\u202a-\u202e\u2066-\u2069\p{Cs}]/u.test(value),
  );
  return value;
}

export function label(value: unknown, max = 512): string {
  const result = text(value, max);
  requireShape(!/[\r\n\t\u2028\u2029]/u.test(result));
  return result;
}

export function id(value: unknown): string {
  const result = label(value, 256);
  requireShape(safeKey(result) && /^[\p{XID_Start}_]\p{XID_Continue}*$/u.test(result));
  return result;
}

export function title(value: Item) {
  return value.title === undefined ? {} : { title: label(value.title) };
}

export function detail(value: Item) {
  return value.detail === undefined ? {} : { detail: text(value.detail, 4096, true) };
}

export function choice(name: string, options: Choice["options"], selected: unknown, multiple: boolean): Choice {
  const available = new Set(options.map((option) => option.value));
  requireShape(
    available.size === options.length && new Set(options.map((option) => option.label)).size === options.length,
  );
  const value = items(selected, multiple ? options.length : 1, 0).map((entry) => label(entry, 1024));
  requireShape(new Set(value).size === value.length && value.every((option) => available.has(option)));
  return { kind: "choice", label: name, options, multiple, value };
}

export function reference(source: Item): Reference {
  const target = oneOf(source.target, ["file", "task", "run"]);
  const value = label(source.value, 1024);
  if (target !== "file") {
    requireShape(
      source.line === undefined && /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$/.test(value) && !value.includes(".."),
    );
    return { kind: "reference", target, value };
  }
  requireShape(!/[\\:#?]|\p{Cf}/u.test(value));
  requireShape(
    value.split("/").every((part) => part && part === part.trim() && !part.startsWith(".") && !part.endsWith(".")),
  );
  if (source.line === undefined) return { kind: "reference", target, value };
  const line = finite(source.line);
  requireShape(Number.isSafeInteger(line) && line >= 1 && line <= 1_000_000);
  return { kind: "reference", target, value, line };
}

export function table(value: Item, flavor: "browser" | "devbox" | "ez"): Block {
  const ez = flavor === "ez";
  const columns = items(value.columns, ez ? 12 : 30).map((column) => label(column, ez ? 240 : 512));
  const rows = items(value.rows, ez ? 80 : 200).map((raw) =>
    items(raw, columns.length, columns.length).map((cell) => {
      if (flavor === "browser") {
        if (cell === null) return "";
        if (typeof cell === "boolean" || typeof cell === "number")
          return String(typeof cell === "number" ? finite(cell) : cell);
      }
      return text(cell, ez ? 1024 : 4096, true);
    }),
  );
  return { kind: "table", ...title(value), columns, rows };
}

export function progress(source: Item): Block {
  const value = finite(source.value);
  const max = finite(source.max);
  requireShape(max > 0 && value >= 0 && value <= max);
  return { kind: "progress", label: label(source.label), value, max };
}
