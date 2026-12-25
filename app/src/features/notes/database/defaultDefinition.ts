import template from "../../../../../crates/notes/tests/fixtures/default-definition.txt?raw";

export function defaultDefinition(id: string): string {
  return template.replace('"id": "ops"', () => '"id": ' + JSON.stringify(id));
}

export function validId(id: string) {
  return /^[\p{Alphabetic}0-9][\p{Alphabetic}0-9_-]{0,63}$/u.test(id);
}

// The creation flows use the database/row branch of the daemon's IDs.
export function creationId(name: string, fallback: "db" | "row") {
  const kept = name
    .trim()
    .replace(/\p{White_Space}/gu, "-")
    .replace(/[^\p{Alphabetic}0-9_-]/gu, "")
    .replace(/-+/g, "-")
    .replace(/^[-_]+/, "");
  return (
    Array.from(kept)
      .slice(0, 64)
      .join("")
      .replace(/[-_]+$/, "") || fallback
  );
}

export function nextId(id: string, number = 2): string {
  const suffix = "-" + number;
  const candidate =
    Array.from(id)
      .slice(0, 64 - suffix.length)
      .join("") + suffix;
  return candidate === id ? nextId(id, number + 1) : candidate;
}
