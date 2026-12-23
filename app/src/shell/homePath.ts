/** The home folder as `~`; other folders, and every folder while home is unknown, stay as they are. */
export function shortFolder(path: string, home?: string) {
  if (!home) return path;
  if (path === home) return "~";
  return path.startsWith(`${home}/`) ? `~${path.slice(home.length)}` : path;
}
