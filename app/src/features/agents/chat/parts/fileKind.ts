import { bytesOf } from "../../../fileBytes";
import { INPUT_BYTES } from "../../limits";
import { shown } from "../unseen";

export const fileName = (name: string) =>
  Array.from(
    name
      .split(/[\\/]/)
      .at(-1)
      ?.replace(/^[a-z]:/i, "")
      .trim()
      .replace(/\p{Cc}/gu, shown) || "파일",
  )
    .slice(0, 120)
    .join("");

const mimeOf = (bytes: Uint8Array) => {
  const start = String.fromCharCode(...bytes.subarray(0, 12));
  if (start.startsWith("\x89PNG\r\n\x1a\n")) return "image/png";
  if (start.startsWith("\xff\xd8\xff")) return "image/jpeg";
  if (/^GIF8[79]a/.test(start)) return "image/gif";
  if (start.startsWith("RIFF") && start.slice(8) === "WEBP") return "image/webp";
};

export async function fileKind(file: File): Promise<{ mime: string } | { text: string } | undefined> {
  const mime = mimeOf(await bytesOf(file.slice(0, 12)));
  if (mime) return { mime };
  if (file.size > INPUT_BYTES) return;
  const bytes = await bytesOf(file);
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return;
  }
  // An SVG document may have an XML declaration, comments or a doctype before its root.
  const root = text
    .trimStart()
    .replace(
      /^(?:(?:<\?[\s\S]*?\?>|<!--[\s\S]*?-->|<!DOCTYPE\s(?:[^>"'[]|"[^"]*"|'[^']*')*(?:\[(?:[^\]"']|"[^"]*"|'[^']*')*\]\s*)?>)\s*)+/i,
      "",
    );
  if (
    !text.trim() ||
    text.includes("\0") ||
    /^<(?:[\w.-]+:)?svg(?=[\s/>])/i.test(root) ||
    /^\s*(%PDF-|PK\x03\x04)/.test(text)
  )
    return;
  return { text };
}
