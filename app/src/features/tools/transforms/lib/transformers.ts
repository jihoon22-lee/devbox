import { applyEdits, createScanner, format } from "jsonc-parser";
import { localizedError } from "../../../../rpc/messages";
import { convertByteEncoding } from "./byteCodec";
import {
  htmlEntityDecode,
  htmlEntityEncode,
  runTextTransform,
  urlComponentDecode,
  urlComponentEncode,
} from "./textEncoding";

export { decodeJwt } from "./jwt";
export {
  htmlEntityDecode,
  htmlEntityEncode,
  urlComponentDecode,
  urlComponentEncode,
} from "./textEncoding";

// 반환 타입을 명시해 ok/fail 두 분기가 항상 같은 모양({ output, error? })을 갖게 한다.
// (동작 변화 없음 — ok()가 error를 안 채우는 건 원래와 동일하고, 타입에서만 optional로 통일한다.)
type TransformResult = { output: string; error?: string };

function ok(output: string): Promise<TransformResult> {
  return Promise.resolve({ output });
}
function fail(e: unknown, fallback = "변환하지 못했습니다."): Promise<TransformResult> {
  return Promise.resolve({ output: "", error: localizedError(e, fallback) });
}

// 아래 순수 함수들은 테스트를 위해 export한다 (동작은 바꾸지 않음).

export function formatJson(input: string, mode: "format" | "minify") {
  try {
    // Validate strict JSON, but never serialize the parsed JS values: numbers,
    // duplicate names and string escapes must retain their original tokens.
    JSON.parse(input);
    if (mode === "format") {
      return ok(applyEdits(input, format(input, undefined, { insertSpaces: true, tabSize: 2, eol: "\n" })));
    }
    const scanner = createScanner(input, true);
    const tokens: string[] = [];
    // EOF is the only zero-length scanner token.
    for (scanner.scan(); scanner.getTokenLength() > 0; scanner.scan()) {
      tokens.push(input.slice(scanner.getTokenOffset(), scanner.getTokenOffset() + scanner.getTokenLength()));
    }
    return ok(tokens.join(""));
  } catch {
    return Promise.resolve({ output: "", error: "JSON 형식이 올바르지 않습니다." });
  }
}

export function toBase64(input: string) {
  const result = convertByteEncoding(input, "utf8", "base64");
  return result.error ? fail(new Error(result.error.message)) : ok(result.output);
}

export function fromBase64(input: string) {
  const result = convertByteEncoding(input, "base64", "utf8");
  return result.error ? fail(new Error(result.error.message)) : ok(result.output);
}

export const jsonFormatter = () => (input: string) => formatJson(input, "format");
export const jsonMinifier = () => (input: string) => formatJson(input, "minify");
export const base64Encode = () => toBase64;
export const base64Decode = () => fromBase64;

/** URL component codec aliases retained for existing callers and fixtures. */
export function urlEncode(input: string): string {
  return urlComponentEncode(input);
}
export function urlDecode(input: string): string {
  return urlComponentDecode(input);
}

export const runUrlEncode = (input: string) => runTextTransform(urlComponentEncode, input);
export const runUrlDecode = (input: string) => runTextTransform(urlComponentDecode, input);
export const runHtmlEntityEncode = (input: string) => runTextTransform(htmlEntityEncode, input);
export const runHtmlEntityDecode = (input: string) => runTextTransform(htmlEntityDecode, input);

/** 타임스탬프 문자열을 Date로 해석한다. 1e12 미만이면 초 단위로 보고 ms로 환산하고,
 *  숫자로 못 읽으면 날짜 문자열로 파싱을 시도한다. 해석 불가하면 null. */
export function parseTimestampInput(input: string): Date | null {
  const num = Number(input);
  const date = Number.isFinite(num) ? new Date(num < 1e12 ? num * 1000 : num) : new Date(input);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function convertTimestamp(input: string) {
  const t = input.trim();
  if (!t) return ok("");
  const date = parseTimestampInput(t);
  if (!date) return fail(new Error("날짜로 해석할 수 없습니다"));
  return ok(date.toLocaleString());
}

/** UPPER/lower/Pascal/camel/kebab/snake 6종 표기를 한 번에 계산해 여러 줄 문자열로 합친다. */
export function convertCase(input: string): string {
  const camel = input
    .replace(/(?:^\w|[A-Z]|\b\w)/g, (w, idx) => (idx === 0 ? w.toLowerCase() : w.toUpperCase()))
    .replace(/\s+/g, "");
  const kebab = input.toLowerCase().replace(/[\s_]+/g, "-");
  const snake = input.toLowerCase().replace(/[\s-]+/g, "_");
  const pascal = camel.charAt(0).toUpperCase() + camel.slice(1);
  const upper = input.toUpperCase();
  const lower = input.toLowerCase();
  return [
    `UPPER: ${upper}`,
    `lower: ${lower}`,
    `Pascal: ${pascal}`,
    `camel: ${camel}`,
    `kebab: ${kebab}`,
    `snake: ${snake}`,
  ].join("\n");
}
