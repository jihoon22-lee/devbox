import type { RpcClient } from "../../rpc/client";

export type NoteLink = { kind: "wiki"; target: string } | { kind: "md"; href: string };
export type LinkResult =
  | { kind: "note"; path: string; heading?: string }
  | { kind: "choose"; paths: string[]; heading?: string }
  | { kind: "none" };

const decode = (value: string) => {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
};

/** The note part and the heading of a link. A Markdown path stays encoded: the daemon decodes it. */
function split(link: NoteLink): { name: string; heading?: string } {
  const raw = link.kind === "wiki" ? link.target : link.href;
  const hash = raw.indexOf("#");
  const name = (hash < 0 ? raw : raw.slice(0, hash)).trim();
  const rest = hash < 0 ? "" : raw.slice(hash + 1);
  const heading = (link.kind === "wiki" ? rest : decode(rest)).trim();
  return heading ? { name, heading } : { name };
}

/**
 * Whether pressing the link does anything. A Markdown link leads to a heading or to a `.md` path in
 * the vault: another scheme, `//`, `\` and other files are left alone.
 */
export function followable(link: NoteLink): boolean {
  const { name, heading } = split(link);
  if (!name) return !!heading;
  if (link.kind === "wiki") return true;
  const path = decode(name);
  return !/^[a-z][a-z0-9+.-]*:|^\/|\\/i.test(path) && /\.md$/i.test(path);
}

/** Where a link of the note `from` leads. Fails as `notes.resolve` does. */
export async function resolveLink(client: RpcClient, from: string, link: NoteLink): Promise<LinkResult> {
  if (!followable(link)) return { kind: "none" };
  const { name, heading } = split(link);
  const place = heading ? { heading } : {};
  if (!name) return { kind: "note", path: from, ...place };
  const { paths, ambiguous } = await client.call("notes.resolve", { target: name, kind: link.kind, from });
  if (ambiguous) return { kind: "choose", paths, ...place };
  return paths[0] ? { kind: "note", path: paths[0], ...place } : { kind: "none" };
}
