// The renderer consumes this closed set only. Never hydrate an agent-provided component by name.
export type Block =
  | { kind: "column" | "row" | "list"; children: string[] }
  | { kind: "text"; text: string; variant: "title" | "heading" | "body" | "caption" | "emphasis" }
  | { kind: "callout"; title?: string; text: string; tone: "neutral" | "accent" | "success" | "warning" | "danger" }
  | { kind: "table"; title?: string; columns: string[]; rows: string[][] }
  | { kind: "progress"; label: string; value: number; max: number }
  | { kind: "checklist"; title?: string; items: Array<{ label: string; detail?: string; checked: boolean }> }
  | {
      kind: "checks";
      title?: string;
      items: Array<{ label: string; detail?: string; status: "passed" | "failed" | "blocked" | "unknown" | "skipped" }>;
    }
  | {
      kind: "comparison";
      title?: string;
      leftLabel: string;
      rightLabel: string;
      rows: Array<{ criterion: string; left: string; right: string; winner?: "left" | "right" | "tie" }>;
    }
  | { kind: "input"; label: string; value: string; multiline?: boolean }
  | {
      kind: "choice";
      label: string;
      options: Array<{ label: string; value: string }>;
      value: string[];
      multiple: boolean;
    }
  | { kind: "checkbox"; label: string; value: boolean }
  | { kind: "button"; child: string; event: string }
  | { kind: "reference"; target: "file" | "task" | "run"; value: string; line?: number };
export type StructuredResult = { surfaceId: string; catalogId: string; raw: string; nodes: Map<string, Block> };
export const CATALOG = {
  basic: "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
  devbox: "urn:devbox:a2ui:catalog:v1",
  browser: "https://agent-browser.local/catalogs/v1",
  ez: "urn:ez-code:a2ui:catalog:v1",
} as const;
