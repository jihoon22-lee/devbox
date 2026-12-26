import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import budgets from "./budgets.json" with { type: "json" };

const rank = (values, p) => values.toSorted((a, b) => a - b)[Math.ceil(p * values.length) - 1];
const rules = {
  ...Object.fromEntries(
    Object.entries(budgets.limits).map(([name, limit]) => [name, { sets: budgets.sets, runs: budgets.runs, limit }]),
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

export function verdict(dir) {
  const rows = new Map();
  const outcomes = new Map();
  let sha;
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".json") && f !== "verdict.json")) {
    const data = JSON.parse(readFileSync(join(dir, file), "utf8"));
    if (!/^[0-9a-f]{40}$/.test(data.sha) || (sha && sha !== data.sha)) throw Error("invalid or mixed SHA");
    sha = data.sha;
    const key = data.testId && data.run + "/" + data.testId;
    if (key && data.interruptions !== undefined) {
      if (outcomes.has(key)) throw Error("duplicate outcome");
      outcomes.set(key, data);
    }
    for (const [name, row] of Object.entries(data.rows)) {
      if (!Object.hasOwn(rules, name)) throw Error("unknown measurement " + name);
      if (rows.has(name)) throw Error("duplicate measurement " + name);
      rows.set(name, { key, row });
    }
  }
  return Object.entries(rules).map(([name, rule]) => {
    const entry = rows.get(name);
    const result = judge(name, rule, entry?.row);
    if (entry?.key) {
      const outcome = outcomes.get(entry.key);
      if (!outcome || outcome.interruptions) result.status = "NOT_RUN";
      else if (outcome.failures) result.status = "FAIL";
    }
    return { ...result, sha };
  });
}

if (import.meta.main) {
  const [, , flag, dir] = process.argv;
  if (flag !== "--read" || !dir) throw Error("usage: node app/acceptance/verdict.mjs --read <directory>");
  const table = verdict(dir);
  writeFileSync(join(dir, "verdict.json"), JSON.stringify(table, null, 2) + "\n", { flag: "wx" });
  console.table(table.map(({ name, unit, limit, p50, p95, status }) => ({ name, unit, limit, p50, p95, status })));
}
