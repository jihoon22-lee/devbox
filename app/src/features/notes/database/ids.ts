// Keep the identifier grammar and the cut before suffixes in sync with notes/src/ids.rs.
export function validKey(key: string): boolean {
  return (
    /^\p{Alphabetic}[\p{Alphabetic}0-9_-]{0,63}$/u.test(key) &&
    !/^(true|false|yes|no|on|off|null|y|n)$/i.test(key) &&
    !["title", "tags", "aliases", "cssclasses"].includes(key) &&
    !key.startsWith("devbox-")
  );
}

export function proposeId(name: string, letter: boolean): string {
  const kept = name
    .replace(/\p{White_Space}/gu, "-")
    .replace(/[^\p{Alphabetic}0-9_-]/gu, "")
    .replace(/-+/g, "-");
  const start = kept.replace(letter ? /^[^\p{Alphabetic}]+/u : /^[-_]+/, "");
  const proposed = Array.from(start)
    .slice(0, 64)
    .join("")
    .replace(/[-_]+$/, "");
  return letter && !validKey(proposed) ? "" : proposed;
}

export function freeId(
  wanted: string,
  fallback: "db" | "row" | "field" | "option" | "view",
  taken: ReadonlySet<string>,
): string {
  const stem = Array.from(wanted || fallback);
  let id = stem.slice(0, 64).join("");
  for (let i = 2; taken.has(id); i++) {
    const suffix = "-" + i;
    id = stem.slice(0, 64 - suffix.length).join("") + suffix;
  }
  // A suffix on "devbox" starts the reserved property prefix.
  return fallback === "field" && !validKey(id) ? freeId("field", fallback, taken) : id;
}

export function validId(id: string) {
  return /^[\p{Alphabetic}0-9][\p{Alphabetic}0-9_-]{0,63}$/u.test(id);
}

export function creationId(name: string, fallback: "db" | "row") {
  return proposeId(name.trim(), false) || fallback;
}
