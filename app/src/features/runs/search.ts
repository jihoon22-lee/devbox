export type RunsSearch = {
  projectId?: string;
  runId?: string;
  task?: string;
};
export function runsSearch(search: Record<string, unknown>): RunsSearch {
  const result: RunsSearch = {};
  for (const key of ["projectId", "runId", "task"] as const) {
    if (typeof search[key] === "string" && search[key].trim()) result[key] = search[key];
  }
  return result;
}
