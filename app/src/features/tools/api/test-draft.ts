import { emptyDraft } from "./model/draft";
import { useApiTabs } from "./store";

/** Quit tests need a real edit. Opening a blank request alone is safe to discard. */
export function editRequest() {
  const tabs = useApiTabs.getState();
  const key = tabs.openNew({ kind: "personal" });
  tabs.setDraft(key, { ...emptyDraft(), url: "https://fixture.invalid/" });
}
