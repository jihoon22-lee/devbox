import { convert } from "./catalog";
import { id, label } from "./catalog/values";
import { MAX_DEPTH, messages, record, requireValid } from "./envelope";
import { type Block, CATALOG, type StructuredResult } from "./model";
import { bindings, update } from "./pointers";

const MAX_COMPONENTS = 120;
const catalogs = new Set<string>(Object.values(CATALOG));

type Component = { catalogId: string; source: Record<string, unknown> };
type Surface = {
  surfaceId: string;
  catalogId: string | undefined;
  model: unknown;
  components: Map<string, Component>;
};

function catalog(value: unknown): string {
  requireValid(typeof value === "string" && catalogs.has(value));
  return value;
}

// Structural edges and action names must be supplied by the component
// definition itself. The data model is only allowed to populate values.
function components(surface: Surface, input: unknown) {
  requireValid(Array.isArray(input) && input.length && input.length <= MAX_COMPONENTS);
  const batch = new Set<string>();
  for (const item of input) {
    const { "@catalogId": override, ...source } = record(item);
    const catalogId = catalog(override === undefined ? surface.catalogId : override);
    const key = id(source.id);
    requireValid(!batch.has(key) && typeof source.component === "string");
    batch.add(key);
    if (source.component === "Button") {
      id(source.child);
      const action = record(source.action, ["event"]);
      const event = record(action.event, ["name", "context"]);
      requireValid(typeof event.name === "string");
      if (event.context !== undefined) record(event.context);
    }
    if (source.component === "Column" || source.component === "Row" || source.component === "List") {
      requireValid(Array.isArray(source.children) && source.children.length <= 100);
      for (const child of source.children) id(child);
    }
    // A later message replaces a component with the same ID, never merges it.
    surface.components.set(key, { catalogId, source });
    requireValid(surface.components.size <= MAX_COMPONENTS);
  }
}

function create(input: unknown): Surface {
  const source = record(input, ["surfaceId", "catalogId", "components", "dataModel", "metadata", "sendDataModel"]);
  requireValid(source.sendDataModel === undefined || source.sendDataModel === false);
  if (source.metadata !== undefined) {
    const metadata = record(source.metadata, ["extensions"]);
    if (metadata.extensions !== undefined) record(metadata.extensions, []);
  }
  const surface: Surface = {
    surfaceId: label(source.surfaceId, 256),
    catalogId: source.catalogId === undefined ? undefined : catalog(source.catalogId),
    model: source.dataModel === undefined ? Object.create(null) : record(source.dataModel),
    components: new Map(),
  };
  if (source.components !== undefined) components(surface, source.components);
  return surface;
}

function apply(surface: Surface | null, input: unknown): Surface | null {
  const message = record(input);
  requireValid(message.version === "1.0" && Object.keys(message).length === 2);
  if (Object.hasOwn(message, "createSurface")) {
    requireValid(!surface);
    return create(message.createSurface);
  }
  if (Object.hasOwn(message, "deleteSurface")) {
    const remove = record(message.deleteSurface, ["surfaceId"]);
    const target = label(remove.surfaceId, 256);
    // In v1.0 deleting an unknown or already deleted surface is a no-op.
    return target === surface?.surfaceId ? null : surface;
  }
  requireValid(surface);
  if (Object.hasOwn(message, "updateComponents")) {
    const changes = record(message.updateComponents, ["surfaceId", "components"]);
    requireValid(changes.surfaceId === surface.surfaceId);
    components(surface, changes.components);
  } else {
    const changes = record(message.updateDataModel, ["surfaceId", "path", "value"]);
    requireValid(changes.surfaceId === surface.surfaceId);
    surface.model = update(surface.model, changes.path, changes.value);
  }
  return surface;
}

function checkTree(nodes: Map<string, Block>) {
  const seen = new Set<string>();
  function visit(key: string, depth: number) {
    requireValid(depth <= MAX_DEPTH && !seen.has(key));
    seen.add(key);
    const node = nodes.get(key);
    requireValid(node);
    if ("children" in node) {
      for (const child of node.children) visit(child, depth + 1);
    } else if (node.kind === "button") {
      requireValid(nodes.get(node.child)?.kind === "text");
      visit(node.child, depth + 1);
    }
  }
  visit("root", 1);
  requireValid(seen.size === nodes.size);
}

/** Render only a complete local snapshot. No partial display on invalid input. */
export function parseSurface(raw: string): StructuredResult | null {
  try {
    let surface: Surface | null = null;
    for (const message of messages(raw)) surface = apply(surface, message);
    requireValid(surface);
    const root = surface.components.get("root");
    requireValid(root);

    // Updates can arrive after the components that depend on them.
    const resolve = bindings(surface.model);
    const nodes = new Map<string, Block>();
    for (const [key, component] of surface.components) {
      const block = convert(component.catalogId, resolve(component.source));
      requireValid(block);
      nodes.set(key, block);
    }
    checkTree(nodes);
    return { raw, surfaceId: surface.surfaceId, catalogId: surface.catalogId ?? root.catalogId, nodes };
  } catch {
    return null;
  }
}
