// Bound the wire representation independently of the expanded component tree.
const MAX_BYTES = 120_000;
const MAX_MESSAGES = 128;
const MAX_WIDTH = 1_024;
export const MAX_DEPTH = 50;

export function requireValid(condition: unknown): asserts condition {
  if (!condition) throw new Error("Invalid or unsupported A2UI message");
}

export function record(value: unknown, allowed?: string[]): Record<string, unknown> {
  requireValid(typeof value === "object" && value !== null && !Array.isArray(value));
  if (allowed) requireValid(Object.keys(value).every((name) => allowed.includes(name)));
  return value as Record<string, unknown>;
}

export function safeKey(name: string) {
  return name !== "__proto__" && name !== "constructor" && name !== "prototype";
}

function validString(value: string) {
  // Escaped lone surrogates are accepted by JSON.parse but are not Unicode scalar values.
  requireValid(!/[\uD800-\uDFFF]/u.test(value) && !value.includes("${"));
}

// JSON.parse silently retains only the last value of a duplicate key. Scan quoted
// tokens before parsing, including escaped aliases. Leave the JSON grammar to the
// platform parser. The depth bound applies before processing any nested values.
function checkKeys(text: string) {
  const stack: Set<string>[] = [];
  for (let i = 0; i < text.length; i++) {
    const token = text[i];
    if (token === "[" || token === "{") {
      requireValid(stack.length < MAX_DEPTH);
      stack.push(new Set());
    } else if (token === "]" || token === "}") {
      requireValid(stack.pop());
    } else if (token === '"') {
      const start = i;
      while (++i < text.length && text[i] !== '"') {
        if (text[i] === "\\") i++;
      }
      requireValid(i < text.length);
      let next = i + 1;
      while (next < text.length && /[ \t\r\n]/.test(text[next]!)) next++;
      if (text[next] !== ":") continue;
      const keys = stack.at(-1);
      const key: string = JSON.parse(text.slice(start, i + 1));
      validString(key);
      requireValid(keys && keys.size < MAX_WIDTH && !keys.has(key) && safeKey(key));
      keys.add(key);
    }
  }
  requireValid(stack.length === 0);
}

function decode(raw: string): unknown {
  try {
    return JSON.parse(raw);
  } catch {
    // JSON Lines is all-or-nothing. A valid prefix is not a result.
    const lines = raw.split("\n").filter((line) => !/^[ \t\r]*$/.test(line));
    requireValid(lines.length > 1 && lines.length <= MAX_MESSAGES);
    return lines.map((line) => JSON.parse(line));
  }
}

export function messages(raw: string): unknown[] {
  requireValid(typeof raw === "string" && raw.length <= MAX_BYTES && new TextEncoder().encode(raw).length <= MAX_BYTES);
  checkKeys(raw);
  const value = decode(raw);
  let remaining = 16_000;
  function inspect(item: unknown) {
    requireValid(--remaining >= 0);
    if (typeof item === "string") validString(item);
    if (typeof item === "number") {
      requireValid(Number.isFinite(item) && (!Number.isInteger(item) || Number.isSafeInteger(item)));
    }
    if (Array.isArray(item)) {
      requireValid(item.length <= MAX_WIDTH);
      for (const child of item) inspect(child);
    } else if (item !== null && typeof item === "object") {
      for (const [key, child] of Object.entries(item)) {
        requireValid(!key.startsWith("@") || key === "@path" || key === "@catalogId");
        inspect(child);
      }
    }
  }
  inspect(value);
  if (Array.isArray(value)) {
    requireValid(value.length && value.length <= MAX_MESSAGES);
    return value;
  }
  const root = record(value);
  if (!Object.hasOwn(root, "messages")) return [root];
  const list = root.messages;
  requireValid(Object.keys(root).length === 1 && Array.isArray(list) && list.length && list.length <= MAX_MESSAGES);
  return list;
}
