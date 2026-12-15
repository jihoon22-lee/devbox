import { useContext, useEffect, useState } from "react";
import type { DefinitionList } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { readWorkspace, WorkspaceOwner, writeWorkspace } from "../projects/workspace";
import type { RunSelection } from "./RunList";
import type { RunsSearch } from "./search";

type Selection = RunSelection & { restored?: boolean };
const valid = (id: unknown): id is string => typeof id === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(id);

function savedRun(projectId: string) {
  const data = readWorkspace(projectId, "run");
  if (data && typeof data === "object" && "runId" in data && valid(data.runId)) return data.runId;
}

// The page remounts for each project and navigation, including repeated links.
function initial(projectId: string | undefined, target?: RunsSearch): Selection | undefined {
  if (target?.runId) return { definitionId: "", runId: target.runId };
  if (target?.task) return { definitionId: target.task };
  const runId = projectId && savedRun(projectId);
  if (runId) return { definitionId: "", runId, restored: true };
}

export function useRunWorkspace(projectId: string, target: RunsSearch | undefined, list?: DefinitionList) {
  const owner = useContext(WorkspaceOwner);
  const [selection, setSelection] = useState(() => initial(owner ? projectId : undefined, target));
  const picked = selection && "definitionId" in selection ? selection : undefined;
  const definition = list?.defs.find((row) => row.def.id === picked?.definitionId);
  const runId = picked?.runId ?? list?.runs.find((run) => run.defId === picked?.definitionId)?.id;
  const detail = useRpcQuery("runtime.get", { runId: runId ?? "" }, { enabled: !!runId });
  const row = detail.data?.run;
  const mismatch = !!row && (row.projectId !== projectId || row.id !== runId);
  const missing = mismatch || detail.error?.code === "runtime.run_not_found";
  const run = missing ? undefined : row;

  useEffect(() => {
    // Automatic selection follows future invocations. Only an explicit run pins a log.
    if (!selection && list?.defs[0]) setSelection({ definitionId: list.defs[0].def.id });
  }, [selection, list]);
  const verifiedId = run?.id;
  const verifiedDefinition = run?.defId;
  useEffect(() => {
    if (!selection) return;
    if (picked?.runId && !picked.definitionId && verifiedDefinition)
      setSelection({ ...picked, definitionId: verifiedDefinition });
    if (!owner) return;
    if (!picked?.runId) {
      if (savedRun(projectId)) writeWorkspace(projectId, "run", undefined);
      return;
    }
    if (missing) {
      if (savedRun(projectId) === picked.runId) writeWorkspace(projectId, "run", undefined);
      if (picked.restored) setSelection(undefined);
      return;
    }
    if (!verifiedId || !verifiedDefinition) return;
    if (valid(verifiedId) && savedRun(projectId) !== verifiedId)
      writeWorkspace(projectId, "run", { runId: verifiedId });
  }, [owner, selection, picked, projectId, missing, verifiedId, verifiedDefinition]);

  return { selection, setSelection, definition, runId, detail, run, mismatch };
}
