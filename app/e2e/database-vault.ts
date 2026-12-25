/** Identical input for switching views, typing below the grid and switching tabs. */
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { join } from "node:path";
import type { Field, View } from "../src/rpc/gen/rpc";
import { percentile, RUNS, SETS, WARMUP } from "./measure";

const seed = 1516;
const sha = (text: string) => createHash("sha256").update(text).digest("hex");
const fields: Field[] = [
  {
    key: "status",
    type: "status",
    name: "상태",
    options: [
      { value: "todo", name: "할 일" },
      { value: "doing", name: "진행 중" },
      { value: "done", name: "완료" },
    ],
  },
  { key: "due", type: "date", name: "기한" },
  { key: "points", type: "number", name: "점수" },
  { key: "checked", type: "checkbox", name: "확인" },
  {
    key: "keywords",
    type: "multi",
    name: "분류",
    options: [
      { value: "ops", name: "운영" },
      { value: "dev", name: "개발" },
    ],
  },
  { key: "memo", type: "text", name: "메모" },
];
const columns = ["memo", "status", "due", "points", "checked", "keywords"];
const views: View[] = [
  { id: "all", name: "전체", type: "table", columns, filters: [], sort: [] },
  {
    id: "sorted",
    name: "진행 중",
    type: "table",
    columns,
    filters: [{ key: "status", op: "is", value: "doing" }],
    sort: [
      { key: "due", dir: "asc" },
      { key: "points", dir: "desc" },
    ],
  },
  { id: "kanban", name: "상태별", type: "board", columns: ["memo", "due"], groupBy: "status", filters: [], sort: [] },
];

export function databaseVault(vault: string, count: 1000 | 5000) {
  const name = "database.md";
  const definition = { version: 1, id: "bench", fields, views };
  const head = "# 점검\n\n~~~devbox-db\n" + JSON.stringify(definition, null, 2) + "\n~~~\n";
  const size = 32 * 1024 - Buffer.byteLength(head);
  const text = head + "\n\n" + ("Page body. ".repeat(7) + "\n\n").repeat(512).slice(0, size - 3) + "\n";
  mkdirSync(join(vault, "rows"), { recursive: true });
  const hashes: string[] = [];
  const digest = createHash("sha256");
  const write = (path: string, contents: string) => {
    writeFileSync(join(vault, path), contents);
    const hash = sha(contents);
    hashes.push(hash);
    digest.update(path + "\0" + hash + "\n");
  };
  write(name, text);
  let state = seed;
  const draw = (max: number) => {
    state = (Math.imul(1664525, state) + 1013904223) >>> 0;
    return Math.floor((state * max) / 2 ** 32);
  };
  const body = ("0123456789abcdef".repeat(4) + "\n").repeat(32).slice(0, 2047) + "\n";
  let firstText = "";
  let revision = 0;
  const token = () => "v-" + String(revision).padStart(7, "0");
  for (let i = 0; i < count; i++) {
    const id = "r" + String(i).padStart(4, "0");
    const status = i === 0 ? "todo" : ["todo", "doing", "done"][draw(3)];
    const note = [
      "---",
      "title: " + id,
      "devbox-row: bench/" + id,
      "status: " + status,
      "due: 2026-12-" + String(draw(28) + 1).padStart(2, "0"),
      "points: " + draw(1000),
      "checked: " + (draw(2) === 1),
      "keywords: " + ["[ops]", "[dev]", "[ops, dev]"][draw(3)],
      "memo: " + (i === 0 ? token() : "memo-" + id),
      "---",
      body,
    ].join("\n");
    if (i === 0) firstText = note;
    write("rows/" + id + ".md", note);
  }
  const first = join(vault, "rows/r0000.md");
  const sha256 = digest.digest("hex");
  return {
    name,
    first,
    at: head.length,
    sha256,
    token,
    fixture: { seed, count, sha256, definitionThenRows: hashes },
    changeFirst() {
      revision++;
      writeFileSync(first, firstText.replace("memo: v-0000000", "memo: " + token()));
      return token();
    },
  };
}

export const busyLoad = 6;
export async function recordSets(
  measure: () => Promise<number>,
  runs = RUNS,
  count = SETS,
  warmup = WARMUP,
  load = () => loadavg()[0]!,
) {
  for (let i = 0; i < warmup; i++) await measure();
  const sample = async () => {
    const started = new Date().toISOString();
    const before = load();
    const samples: number[] = [];
    for (let i = 0; i < runs; i++) {
      const ms = await measure();
      if (!Number.isFinite(ms) || ms <= 0) throw new Error("Invalid measurement");
      samples.push(ms);
    }
    return { started, load: [before, load()], samples, p50: percentile(samples, 0.5), p95: percentile(samples, 0.95) };
  };
  const sets = [];
  for (let i = 0; i < count; i++) {
    const discarded = [];
    for (let attempt = 0; ; attempt++) {
      const round = await sample();
      const busy = round.load.some((value) => value >= busyLoad);
      if (busy && attempt < 3) {
        discarded.push(round);
        continue;
      }
      sets.push({ ...round, ...(busy && { invalid: "무효" }), discarded });
      break;
    }
  }
  const valid = sets.filter((set) => !set.invalid);
  const median = (key: "p50" | "p95") =>
    valid.length
      ? percentile(
          valid.map((set) => set[key]),
          0.5,
        )
      : null;
  return {
    runsPerSet: runs,
    warmup,
    busyLoad,
    sets,
    invalidSets: sets.length - valid.length,
    medianP50: median("p50"),
    medianP95: median("p95"),
  };
}
