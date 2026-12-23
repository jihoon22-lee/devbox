/** How a shell's project link is shown; `undefined` while the list that would name it is still loading. */
export function linkName(
  projects: { data?: { items: { id: string; name: string }[] }; isError: boolean },
  id: string | null | undefined,
) {
  if (!id) return "미연결";
  const name = projects.data?.items.find((project) => project.id === id)?.name;
  // Only a list that has answered can say a project is unknown.
  return name ?? (projects.data || projects.isError ? "프로젝트 확인 불가" : undefined);
}
