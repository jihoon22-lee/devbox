import { MAX_DEPTH, record, requireValid, safeKey } from "./envelope";

function tokens(path: unknown): string[] {
  requireValid(typeof path === "string" && path.length <= 2048);
  if (path === "" || path === ".") return [];
  requireValid(path.startsWith("/"));
  const segments = path.split("/").filter(Boolean);
  requireValid(segments.length <= MAX_DEPTH);
  return segments.map((part) => {
    requireValid(!/~(?![01])/.test(part));
    const key = part.replaceAll("~1", "/").replaceAll("~0", "~");
    requireValid(safeKey(key) && key !== "." && key !== ".." && !key.startsWith("@") && !/\p{Cc}/u.test(key));
    return key;
  });
}

function index(array: unknown[], key: string, append = false): number {
  requireValid(/^(0|[1-9]\d*)$/.test(key));
  const at = Number(key);
  requireValid(at < array.length || (append && at === array.length && at < 1024));
  return at;
}

function read(model: unknown, path: unknown): unknown {
  let current = model;
  for (const key of tokens(path)) {
    if (Array.isArray(current)) current = current[index(current, key)];
    else {
      const object = record(current);
      requireValid(Object.hasOwn(object, key));
      current = object[key];
    }
  }
  requireValid(current !== null && current !== undefined);
  return current;
}

// This mutates only the parser's private JSON tree. Create missing object paths,
// but never assign arbitrary array properties or allocate sparse arrays.
export function update(model: unknown, path: unknown, value: unknown): unknown {
  requireValid(value !== undefined);
  const keys = tokens(path === undefined ? "/" : path);
  const leaf = keys.pop();
  if (leaf === undefined) return value === null ? Object.create(null) : value;
  let parent = model;
  for (const key of keys) {
    if (Array.isArray(parent)) {
      const at = index(parent, key, value !== null);
      if (at === parent.length) parent.push(Object.create(null));
      parent = parent[at];
    } else {
      const object = record(parent);
      if (!Object.hasOwn(object, key)) {
        if (value === null) return model;
        object[key] = Object.create(null);
      }
      parent = object[key];
    }
  }
  if (Array.isArray(parent)) {
    const at = index(parent, leaf, value !== null);
    if (value === null) parent.splice(at, 1);
    else parent[at] = value;
  } else {
    const object = record(parent);
    if (value === null) delete object[leaf];
    else object[leaf] = value;
  }
  return model;
}

// Share one expansion budget across all components. Many short pointers can
// otherwise multiply a modest payload into a very large tree or rendered string.
export function bindings(model: unknown) {
  let remaining = 16_000;
  let characters = 240_000;
  function resolve(value: unknown, depth: number, fromModel: boolean): unknown {
    requireValid(depth <= MAX_DEPTH && --remaining >= 0);
    if (Array.isArray(value)) return value.map((entry) => resolve(entry, depth + 1, fromModel));
    if (value === null || typeof value !== "object") {
      if (typeof value === "string") characters -= value.length;
      requireValid(characters >= 0);
      return value;
    }
    const source = record(value);
    if (Object.hasOwn(source, "@path")) {
      requireValid(!fromModel && Object.keys(source).length === 1);
      return resolve(read(model, source["@path"]), depth + 1, true);
    }
    const output: Record<string, unknown> = Object.create(null);
    for (const [key, child] of Object.entries(source)) {
      characters -= key.length;
      requireValid(characters >= 0 && !key.startsWith("@"));
      output[key] = resolve(child, depth + 1, fromModel);
    }
    return output;
  }
  return (component: Record<string, unknown>) => record(resolve(component, 0, false));
}
