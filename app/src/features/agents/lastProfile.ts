/** The tool a project's last new task used, kept on this PC so the next one starts with it. */
const key = (projectId: string) => `devbox.newTask.lastProfile.${projectId}`;
/** For starts outside a project, and projects that have not chosen a tool of their own yet. */
const LEGACY_KEY = "devbox.lastProfile";

/**
 * The remembered tool id, or "" when there is none. A project with no memory of its own, and a start
 * outside any project, use the global key; a memory of a project's own wins even when that tool is
 * gone, so a stale one is not replaced by another project's choice. Whether the tool still exists is
 * the caller's to check.
 */
export function rememberedProfile(projectId: string | undefined) {
  try {
    return (projectId ? localStorage.getItem(key(projectId)) : null) ?? localStorage.getItem(LEGACY_KEY) ?? "";
  } catch {
    return "";
  }
}

export function rememberProfile(projectId: string | undefined, profile: string) {
  try {
    if (projectId) localStorage.setItem(key(projectId), profile);
    localStorage.setItem(LEGACY_KEY, profile);
  } catch {
    /* Preference storage is optional. */
  }
}
