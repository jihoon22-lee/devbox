import { type ReactNode, useState } from "react";
import type { RunOwner, Suggestion } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import type { MenuItem } from "../../ui";
import { ChooseOwner } from "./ChooseOwner";
import { DefineDialog } from "./DefineDialog";
import { ownerKey } from "./overview";
import { RunSuggestions } from "./RunSuggestions";

/**
 * Adding a definition: where it is kept, what the files of a project suggest, and its window. The window
 * keeps the owner it opened with, whatever the scope of the list becomes.
 */
export function useAddDefinition(
  /** The project the list shows alone. */
  projectId: string | undefined,
  onSaved: () => void,
  ownerLabel: (id: string) => string,
  home?: string,
): {
  /** What [작업 추가 ▾] offers. */
  items: MenuItem[];
  /** Asks where the definition is kept, with personal as the first answer. */
  choose(): void;
  suggestions: ReactNode;
  dialogs: ReactNode;
} {
  const [adding, setAdding] = useState<{ owner: RunOwner; suggestion?: Suggestion }>();
  /** The place that is chosen when the question opens. */
  const [choosing, setChoosing] = useState<RunOwner>();
  // The project whose suggestions are open; they leave with its scope.
  const [detect, setDetect] = useState<string>();
  if (detect && detect !== projectId) setDetect(undefined);
  const found = useRpcQuery("runtime.detect", { projectId: detect ?? "" }, { enabled: !!detect });
  const choose = () => setChoosing({ kind: "personal" });
  const inProject = (id: string): MenuItem[] => {
    const owner: RunOwner = { kind: "project", id };
    return [
      { label: "직접 추가", onSelect: () => setAdding({ owner }), afterClose: true },
      { label: "자동 감지 제안", onSelect: () => setDetect(id), afterClose: true },
      { label: "다른 곳에 추가…", onSelect: () => setChoosing(owner), afterClose: true },
    ];
  };
  return {
    items: projectId ? inProject(projectId) : [{ label: "직접 추가", onSelect: choose, afterClose: true }],
    choose,
    suggestions: detect && (
      <RunSuggestions
        items={found.data}
        isPending={found.isPending}
        error={found.isError ? found.error : null}
        onRetry={() => void found.refetch()}
        onPick={(suggestion) => setAdding({ owner: { kind: "project", id: detect }, suggestion })}
        onClose={() => setDetect(undefined)}
      />
    ),
    dialogs: (
      <>
        {choosing && (
          <ChooseOwner
            home={home}
            initial={choosing}
            onPick={(owner) => {
              setChoosing(undefined);
              setAdding({ owner });
            }}
            onClose={() => setChoosing(undefined)}
          />
        )}
        {adding && (
          <DefineDialog
            key={`${ownerKey(adding.owner)}/${adding.suggestion?.id ?? "new"}`}
            owner={adding.owner}
            projectLabel={adding.owner.kind === "project" ? ownerLabel(adding.owner.id) : undefined}
            suggestion={adding.suggestion}
            onClose={() => setAdding(undefined)}
            onSaved={() => {
              onSaved();
              if (detect) void found.refetch();
            }}
          />
        )}
      </>
    ),
  };
}
