import type { ChatAnswer, ChatField } from "../../../rpc/gen/rpc";

export type FieldValues = Record<string, string[]>;

/** A tool can name a field after a property of Object.prototype. */
export const ownValue = <T>(entries: Record<string, T>, name: string): T | undefined =>
  Object.hasOwn(entries, name) ? entries[name] : undefined;

export const firstValues = (fields: ChatField[]): FieldValues =>
  Object.fromEntries(fields.map((field) => [field.name, [...field.preset]]));

/** What of a field goes to the daemon. Its check is mirrored: an option may be the empty string. */
function filled(field: ChatField, values: FieldValues): string[] {
  const given = ownValue(values, field.name) ?? [];
  const typed = field.kind === "number" ? given.map((value) => value.trim()) : given;
  return typed.filter((value) => value !== "" || field.options.some((option) => option.value === ""));
}

export const missing = (fields: ChatField[], values: FieldValues): string | undefined =>
  fields.find((field) => field.required && !filled(field, values).length)?.name;

export const toAnswer = (fields: ChatField[], values: FieldValues): ChatAnswer => ({
  type: "fields",
  fields: fields.map((field) => ({ name: field.name, values: filled(field, values) })),
});

/** The answer as the next instruction. A secret is left out: the draft is saved. */
export const toDraft = (fields: ChatField[], values: FieldValues): string =>
  fields
    .filter((field) => !field.secret)
    .map((field) => {
      const picked = filled(field, values).map(
        (value) => field.options.find((option) => option.value === value)?.label ?? value,
      );
      return `${field.label || field.name}: ${picked.join(", ")}`;
    })
    .join("\n");
