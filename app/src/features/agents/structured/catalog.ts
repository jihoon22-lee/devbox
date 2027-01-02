import { browserWidget, commonWidget } from "./catalog/display";
import { ezWidget } from "./catalog/ez";
import {
  bool,
  choice,
  fields,
  finite,
  type Item,
  id,
  items,
  label,
  object,
  oneOf,
  requireShape,
  text,
} from "./catalog/values";
import { type Block, CATALOG } from "./model";

type Variant = Extract<Block, { kind: "text" }>["variant"];

function textVariant(catalog: string, variant: unknown): Variant {
  if (variant === undefined) return "body";
  if (catalog === CATALOG.basic) return oneOf(variant, ["body", "caption"]);
  if (catalog === CATALOG.devbox) return oneOf(variant, ["body", "caption", "heading", "title", "emphasis"]);
  switch (oneOf(variant, ["h1", "h2", "h3", "h4", "h5", "subtitle", "body", "caption"])) {
    case "h1":
      return "title";
    case "h2":
    case "h3":
    case "h4":
    case "h5":
      return "heading";
    case "body":
      return "body";
    default:
      return "caption";
  }
}

// Only a plain, fully resolved object is valid. No context data enters a button or a draft.
function context(value: unknown) {
  let remaining = 1024;
  function visit(input: unknown, depth: number) {
    remaining--;
    requireShape(remaining >= 0 && depth <= 16);
    if (input === null || typeof input === "boolean") return;
    if (typeof input === "string") {
      text(input, 16_384, true);
      return;
    }
    if (typeof input === "number") {
      finite(input);
      return;
    }
    if (Array.isArray(input)) {
      for (const child of items(input, 256, 0)) visit(child, depth + 1);
      return;
    }
    for (const [key, child] of Object.entries(object(input))) {
      label(key, 256);
      visit(child, depth + 1);
    }
  }
  visit(object(value), 0);
}

function button(source: Item): Block {
  fields(source, "child", "action", "variant");
  if (source.variant !== undefined) oneOf(source.variant, ["default", "primary", "borderless"]);
  const action = fields(source.action, "event");
  const event = fields(action.event, "name", "context");
  const name = label(event.name, 128);
  requireShape(/^[\p{XID_Start}_][\p{XID_Continue}.-]*$/u.test(name));
  if (event.context !== undefined) context(event.context);
  return { kind: "button", child: id(source.child), event: name };
}

function picker(source: Item, devbox: boolean): Block {
  if (devbox) fields(source, "label", "options", "value", "multiple");
  else fields(source, "label", "options", "value", "variant", "displayStyle", "filterable");
  if (source.displayStyle !== undefined) oneOf(source.displayStyle, ["checkbox", "chips"]);
  if (source.filterable !== undefined) bool(source.filterable);
  const multiple = devbox
    ? source.multiple !== undefined && bool(source.multiple)
    : source.variant !== undefined &&
      oneOf(source.variant, ["mutuallyExclusive", "multipleSelection"]) === "multipleSelection";
  const options = items(source.options, 50).map((entry) => {
    const option = fields(entry, "label", "value");
    return { label: label(option.label), value: label(option.value, 1024) };
  });
  return choice(!devbox && source.label === undefined ? "선택" : label(source.label), options, source.value, multiple);
}

function layout(component: "Row" | "Column" | "List", p: Item): Block {
  fields(p, "children", "align", component === "List" ? "direction" : "justify");
  if (p.align !== undefined) oneOf(p.align, ["start", "center", "end", "stretch"]);
  if (p.justify !== undefined)
    oneOf(p.justify, ["start", "center", "end", "spaceAround", "spaceBetween", "spaceEvenly", "stretch"]);
  if (p.direction !== undefined) oneOf(p.direction, ["vertical", "horizontal"]);
  const children = items(p.children, 100).map(id);
  requireShape(new Set(children).size === children.length);
  return { kind: component === "Row" ? "row" : component === "Column" ? "column" : "list", children };
}

function basic(catalog: string, component: string, p: Item): Block | null {
  switch (component) {
    case "Text":
      fields(p, "text", "variant");
      return { kind: "text", text: text(p.text), variant: textVariant(catalog, p.variant) };
    case "Column":
    case "Row":
    case "List":
      return layout(component, p);
    case "Button":
      return button(p);
    case "TextField": {
      fields(p, "label", "value", "placeholder", "variant");
      // The renderer offers plain text only. An obscured value must never turn into visible text.
      if (p.variant !== undefined) oneOf(p.variant, ["shortText", "longText"]);
      if (p.placeholder !== undefined) text(p.placeholder, 512, true);
      return {
        kind: "input",
        label: label(p.label),
        value: text(p.value, 8192, true),
        multiline: p.variant === "longText",
      };
    }
    case "CheckBox":
      fields(p, "label", "value");
      return { kind: "checkbox", label: label(p.label), value: bool(p.value) };
    case "ChoicePicker":
      return picker(p, false);
    default:
      return null;
  }
}

/** Only the resolved, explicitly selected catalog may interpret a component.
 * Structural edges are validated across the whole graph by parseSurface. */
export function convert(catalogId: string, component: Record<string, unknown>): Block | null {
  try {
    const catalog = oneOf(catalogId, Object.values(CATALOG));
    const { id: key, component: name, weight, ...props } = object(component);
    id(key);
    requireShape(typeof name === "string");
    if (weight !== undefined) requireShape(finite(weight) >= 0);
    const shared = basic(catalog, name, props);
    if (shared || catalog === CATALOG.basic) return shared;
    if (catalog === CATALOG.ez) return ezWidget(name, props);
    if (catalog === CATALOG.browser) return browserWidget(name, props);
    if (name === "Choice") return picker(props, true);
    return commonWidget(name, props, false);
  } catch {
    return null;
  }
}
