/** Decode the quoted forms that can spell an ID or a field key (properties.rs key_line). */
export function propertyKey(line: string): string | undefined {
  const found = /^("(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[^\s"'#][^:#]*?)[ \t]*:(?=[ \t]|$)/.exec(line);
  if (!found) return;
  const key = found[1]!;
  if (key.startsWith("'")) return key.slice(1, -1).replaceAll("''", "'");
  if (!key.startsWith('"')) return key;
  return key
    .slice(1, -1)
    .replace(/\\(?:x([\da-fA-F]{2})|u([\da-fA-F]{4})|U([\da-fA-F]{8})|(.))/g, (_whole, x, u, U, other) => {
      if (other !== undefined) return ['"', "/", "\\", " "].includes(other) ? other : "\ufffd";
      const point = Number.parseInt(x ?? u ?? U, 16);
      return point <= 0x10ffff ? String.fromCodePoint(point) : "\ufffd";
    });
}
export function propertyLine(front: string, key: string) {
  const end = front.split("\n");
  for (let i = 1; i < end.length && end[i] !== "---"; i++) if (propertyKey(end[i]!) === key) return i + 1;
  return 1;
}
