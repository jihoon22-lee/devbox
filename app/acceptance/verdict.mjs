import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import budgets from "./budgets.json" with { type: "json" };

const rank = (values, p) => values.toSorted((a, b) => a - b)[Math.ceil(p * values.length) - 1];
const rules = {
  ...Object.fromEntries(
    Object.entries(budgets.limits).map(([name, limit]) => [
      name,
      { sets: budgets.sets, runs: budgets.runsByName[name] ?? budgets.runs, limit },
    ]),
  ),
  ...budgets.singleSet,
};

function judge(name, rule, row) {
  const { limit, unit = budgets.unit, runs, sets: count = 1 } = rule;
  const missing = { name, unit, limit, status: "NOT_RUN" };
  const sets = row?.sets;
  if (!Array.isArray(sets) || sets.length !== count) return missing;
  const each = [];
  for (const [index, set] of sets.entries()) {
    if (set?.set !== index || !Array.isArray(set.samples) || set.samples.length !== runs) return missing;
    if (set.samples.some((s, i) => s?.index !== i || !Number.isFinite(s.ms) || s.ms < 0)) return missing;
    const values = set.samples.map((s) => s.ms);
    each.push({ p50: rank(values, 0.5), p95: rank(values, 0.95) });
  }
  const median = (k) =>
    rank(
      each.map((s) => s[k]),
      0.5,
    );
  const p50 = median("p50"),
    p95 = median("p95");
  const status = limit === null ? "observed" : p95 > limit || p50 > rule.p50 ? "FAIL" : "PASS";
  return { name, unit, limit, p50, p95, status, each };
}

// The installed harness is the only judge of the echo, flood window, recovery and cleanup.
// sc10 carries the launch pid/port and the unchanged cases/SC10.json as row.
function sc10(path) {
  const script = `import json, sys, sc10
with open(sys.argv[1]) as f:
    data = json.load(f)["sc10"]
try:
    print(json.dumps(sc10.evaluate(data["row"], data["pid"], data["port"])))
except (KeyError, TypeError, ValueError, IndexError, AttributeError, OverflowError):
    print('{"pass":false}')`;
  return JSON.parse(
    execFileSync("python3", ["-B", "-c", script, resolve(path)], {
      cwd: new URL("../../acceptance/harness/", import.meta.url),
      encoding: "utf8",
    }),
  );
}

function readRun(dir, expectedRun, expectedSha) {
  const rows = new Map();
  const outcomes = new Map();
  let sha = expectedSha;
  let terminal;
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".json") && f !== "verdict.json")) {
    const data = JSON.parse(readFileSync(join(dir, file), "utf8"));
    if (!/^[0-9a-f]{40}$/.test(data.sha) || (sha && sha !== data.sha)) throw Error("invalid or mixed SHA");
    sha = data.sha;
    if (expectedRun && data.run !== expectedRun) throw Error("source run mismatch");
    if (data.sc10 !== undefined) {
      if (terminal) throw Error("duplicate SC10");
      terminal = sc10(join(dir, file));
    }
    const key = data.run && data.testId && JSON.stringify([data.run, data.testId]);
    if (key && data.interruptions !== undefined && Object.keys(data.rows).length === 0) {
      if (outcomes.has(key)) throw Error("duplicate outcome");
      outcomes.set(key, data);
    }
    for (const [name, row] of Object.entries(data.rows)) {
      if (!Object.hasOwn(rules, name)) throw Error("unknown measurement " + name);
      if (rows.has(name)) throw Error("duplicate measurement " + name);
      rows.set(name, { key, row });
    }
  }
  return { rows, outcomes, sha, terminal };
}

function completion(run, key) {
  const outcome = run.outcomes.get(key);
  if (!outcome || outcome.interruptions !== 0 || !Number.isInteger(outcome.failures)) return "NOT_RUN";
  return outcome.failures === 0 ? undefined : "FAIL";
}

export function verdict(dir) {
  const run = readRun(dir);
  const { sha, terminal } = run;
  const sources = new Map();
  return Object.entries(rules).map(([name, rule]) => {
    if (rule.sc10 && terminal) {
      const { pass, ...metrics } = terminal;
      return {
        name,
        sha,
        unit: budgets.unit,
        limit: rule.limit,
        status: pass ? "PASS" : "FAIL",
        p50: name === "sc10-echo" ? metrics.p50 : undefined,
        p95: metrics[rule.sc10],
        pingCount: metrics.pingCount,
        floodMs: metrics.floodMs,
      };
    }
    const entry = run.rows.get(name);
    let row = rule.sc10 ? undefined : entry?.row;
    let status;
    if (Array.isArray(row?.sets) && row.sets.some((s) => s?.sourceRun !== undefined || s?.sourceSet !== undefined)) {
      const used = new Set();
      const sets = [];
      for (const [index, ref] of row.sets.entries()) {
        const { sourceRun, sourceSet } = ref ?? {};
        const key = JSON.stringify([sourceRun, sourceSet]);
        if (
          ref?.set !== index ||
          typeof sourceRun !== "string" ||
          !/^[a-zA-Z0-9_-]+$/.test(sourceRun) ||
          !Number.isInteger(sourceSet) ||
          sourceSet < 0 ||
          used.has(key)
        )
          break;
        used.add(key);
        const path = resolve(dir, "..", sourceRun);
        if (!existsSync(path)) break;
        if (!sources.has(sourceRun)) sources.set(sourceRun, readRun(path, sourceRun, sha));
        const source = sources.get(sourceRun);
        const original = source.rows.get(name);
        const originals = original?.row?.sets;
        if (!Array.isArray(originals)) break;
        const set = originals[sourceSet];
        if (set?.set !== sourceSet || set.sourceRun !== undefined || set.sourceSet !== undefined) break;
        status = completion(source, original.key);
        if (status) break;
        sets.push({ ...set, set: index });
      }
      row = sets.length === row.sets.length ? { sets } : undefined;
    } else if (entry && (Object.hasOwn(budgets.limits, name) || name === "suggest-files-first" || entry.key)) {
      status = completion(run, entry.key);
    }
    const result = judge(name, rule, row);
    return { ...result, status: status ?? result.status, sha };
  });
}

if (import.meta.main) {
  const [, , flag, dir] = process.argv;
  if (flag !== "--read" || !dir) throw Error("usage: node app/acceptance/verdict.mjs --read <directory>");
  const table = verdict(dir);
  writeFileSync(join(dir, "verdict.json"), JSON.stringify(table, null, 2) + "\n", { flag: "wx" });
  console.table(table.map(({ name, unit, limit, p50, p95, status }) => ({ name, unit, limit, p50, p95, status })));
}
