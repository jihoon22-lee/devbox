import template from "../../../../../crates/notes/tests/fixtures/default-definition.txt?raw";

export function defaultDefinition(id: string): string {
  return template.replace('"id": "ops"', () => '"id": ' + JSON.stringify(id));
}
