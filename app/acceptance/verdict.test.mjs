import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { streamAnswer } from "../e2e/measure.ts";
import { verdict } from "./verdict.mjs";

function run(t, ...files) {
  const dir = mkdtempSync(join(tmpdir(), "verdict-"));
  t.after(() => rmSync(dir, { recursive: true }));
  files.forEach((file, i) => writeFileSync(join(dir, i + ".json"), JSON.stringify(file)));
  return verdict(dir);
}
function sample(id = "tab-shell", sha = "a".repeat(40)) {
  const sets = [0, 70, 40].map((n, set) => ({
    set,
    load: [12, 11],
    p95: 999,
    samples: Array.from({ length: 30 }, (_, index) => ({ index, ms: n + 30 - index })),
  }));
  return { sha, run: "test", testId: "tabs", rows: { [id]: { sets } } };
}
const success = { ...sample(), rows: {}, failures: 0, interruptions: 0 };
test("empty folder lists missing measurements", (t) => {
  const table = run(t);
  assert.ok(table.length >= 17);
  assert.ok(table.every((row) => row.status === "NOT_RUN"));
});
test("recomputes nearest ranks, takes the middle set statistic and keeps busy samples", (t) => {
  const file = sample();
  const row = () => run(t, file, success).find((r) => r.name === "tab-shell");
  assert.equal(row().p50, 55);
  assert.equal(row().p95, 69);
  assert.equal(row().status, "PASS");
  for (const set of file.rows["tab-shell"].sets) for (const s of set.samples) s.ms += 40;
  assert.equal(row().status, "FAIL");
  assert.equal(run(t, sample("commands-1000"), success).find((r) => r.name === "commands-1000").status, "observed");
});
test("rejects missing, duplicate or invalid samples and incomplete sets", (t) => {
  for (const corrupt of [
    (sets) => sets.pop(),
    (sets) => sets[0].samples.pop(),
    (sets) => {
      sets[0].samples[1].index = 0;
    },
    (sets) => {
      sets[2].set = 0;
    },
    (sets) => {
      sets[0].samples[0].ms = null;
    },
    (sets) => {
      sets[0].samples[0].ms = -1;
    },
  ]) {
    const file = sample();
    corrupt(file.rows["tab-shell"].sets);
    assert.equal(run(t, file, success).find((r) => r.name === "tab-shell").status, "NOT_RUN");
  }
});
test("never merges repeated rows or different revisions", (t) => {
  assert.throws(() => run(t, sample(), sample()), /duplicate/);
  assert.throws(() => run(t, sample(), sample("tab-log", "b".repeat(40))), /SHA/);
});

test("does not pass a sample from an interrupted test or failed cleanup", (t) => {
  const file = { ...sample(), testId: "tabs" };
  const result = { ...file, rows: {}, interruptions: 1 };
  assert.equal(run(t, file, result).find((r) => r.name === "tab-shell").status, "NOT_RUN");
  assert.equal(
    run(t, file, { ...result, interruptions: 0, failures: 1 }).find((r) => r.name === "tab-shell").status,
    "FAIL",
  );
});

test("browser rows require a completed test even without a test ID", (t) => {
  for (const file of [sample(), { ...sample(), testId: undefined }, { ...sample(), interruptions: 0, failures: 0 }])
    assert.equal(run(t, file).find((r) => r.name === "tab-shell").status, "NOT_RUN");
});

test("joins only distinct successful source sets at this SHA and reads their original times", (t) => {
  const root = mkdtempSync(join(tmpdir(), "join-"));
  t.after(() => rmSync(root, { recursive: true }));
  const dir = join(root, "joined");
  const src = join(root, "test");
  mkdirSync(dir);
  mkdirSync(src);
  const origin = sample();
  const sets = origin.rows["tab-shell"].sets.map((s) => ({ ...s, sourceRun: "test", sourceSet: s.set }));
  const check = (source = origin, outcome = success) => {
    writeFileSync(
      join(dir, "joined.json"),
      JSON.stringify({ sha: origin.sha, run: "joined", rows: { "tab-shell": { sets } } }),
    );
    writeFileSync(join(src, "tabs.json"), JSON.stringify(source));
    writeFileSync(join(src, "outcome.json"), JSON.stringify(outcome));
    return verdict(dir).find((r) => r.name === "tab-shell");
  };
  assert.equal(check().status, "PASS");
  assert.equal(check(undefined, { ...success, testId: "elsewhere" }).status, "NOT_RUN");
  assert.equal(check(undefined, { ...success, interruptions: 1 }).status, "NOT_RUN");
  assert.equal(check(undefined, { ...success, failures: 1 }).status, "FAIL");
  const sha = "b".repeat(40);
  assert.throws(() => check({ ...origin, sha }, { ...success, sha }), /SHA/);
  sets[1].samples = sets[0].samples;
  assert.equal(check().p95, 69);
  sets[1].sourceSet = 0;
  assert.equal(check().status, "NOT_RUN");
});

test("SC10 uses the installed evaluator over the entire flood", (t) => {
  const pid = 123,
    port = 9222;
  const row = {
    appPid: pid,
    port,
    labels: ["popout-agent-736331302d61", "popout-agent-736331302d62"],
    cleaned: true,
    stopPingsFailed: false,
    echo: { warmup: 10, inputBytes: 1, samples: Array(200).fill(5) },
    flood: { bytes: 100_000_000, started: 0, finished: 21, recoveryMs: 10 },
    pings: Array.from({ length: 21 }, (_, started) => ({ started, finished: started + 1, ms: 5 })),
  };
  const check = () =>
    run(t, { sha: success.sha, rows: {}, sc10: { pid, port, row } }).find((r) => r.name === "sc10-ping");
  assert.equal(check().status, "PASS");
  assert.equal(check().pingCount, 21);
  row.pings[19].ms = row.pings[20].ms = 120;
  assert.equal(check().status, "FAIL");
  row.pings.pop();
  row.pings[19].ms = 5;
  assert.equal(check().status, "FAIL");
  row.flood.finished = 20;
  row.flood.bytes = 99;
  assert.equal(check().status, "FAIL");
});

test("the final answer has each marker once even if an identical replay was coalesced", () => {
  const marks = Array.from({ length: 30 }, (_, i) => "⟦" + i + ":123⟧");
  const full = marks.join("");
  const check = (text) => streamAnswer(text, full.replaceAll("123", "$now"), 30).valid;
  assert.equal(check(full), true);
  assert.equal(check(full + marks[7]), false);
  assert.equal(check(full.replace(marks[7], "")), false);
  assert.equal(check(full.replace(marks[7], "⟦31:123⟧")), false);
});

test("missing clock observations stay local, shared failures affect both rows", (t) => {
  const total = "stream-mixed-100KiB-total",
    received = "stream-mixed-100KiB-received";
  const file = sample(total);
  file.rows[received] = sample(received).rows[received];
  file.rows[total].sets[0].samples[1].ms = null;
  const statuses = (outcome) => {
    const table = run(t, file, outcome);
    return [total, received].map((name) => table.find((row) => row.name === name).status);
  };
  assert.deepEqual(statuses(success), ["NOT_RUN", "PASS"]);
  assert.deepEqual(statuses({ ...success, failures: 1 }), ["FAIL", "FAIL"]);
});

test("SC3 checks each completion surface independently of approval", (t) => {
  const row = "done-shown-row",
    bell = "done-shown-bell";
  const request = "request-shown-row";
  const file = sample(request);
  const statuses = () => {
    const table = run(t, file, success);
    return [request, row, bell].map((name) => table.find((r) => r.name === name)?.status);
  };
  assert.deepEqual(statuses(), ["PASS", "NOT_RUN", "NOT_RUN"]);
  for (const name of [row, bell]) {
    file.rows[name] = sample(name).rows[name];
    for (const set of file.rows[name].sets) {
      set.samples.length = 20;
      for (const s of set.samples) s.ms = 2000;
    }
  }
  assert.deepEqual(statuses(), ["PASS", "PASS", "PASS"]);
  for (const name of [row, bell]) {
    for (const set of file.rows[name].sets) for (const s of set.samples) s.ms++;
    assert.deepEqual(statuses(), name === row ? ["PASS", "FAIL", "PASS"] : ["PASS", "PASS", "FAIL"]);
    for (const set of file.rows[name].sets) for (const s of set.samples) s.ms--;
  }
  file.rows[row].sets[1].samples.pop();
  assert.deepEqual(statuses(), ["PASS", "NOT_RUN", "PASS"]);
});
