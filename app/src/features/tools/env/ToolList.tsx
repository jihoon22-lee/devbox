import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { clockText } from "../../runs/runPresentation";
import { DoctorList } from "./DoctorList";
import { useFavouriteTools } from "./favourites";
import { ToolRow } from "./ToolRow";
import { type ToolCard, toolCards, toolName } from "./toolChecks";
import { useDoctor, useRefreshNotice } from "./useDoctor";

/** The environment check: favourites, development tools, agent tools and the other checks. */
export function ToolList() {
  const { report, readMs, failedAt, error, busy, recheck, refresh } = useDoctor();
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const favourites = useFavouriteTools((state) => state.ids);
  const notice = useRefreshNotice();
  if (!report) return null;
  const { cards, other } = toolCards(report.checks);
  const top = favourites.flatMap((id) => cards.find((card) => card.id === id) ?? []);
  const rest = (group: ToolCard["group"]) => cards.filter((card) => card.group === group && !top.includes(card));
  const profileOf = (card: ToolCard) => {
    const name = toolName(card);
    const hooks = name === "agy" ? "antigravity" : name;
    if (card.group !== "agent") return undefined;
    // Custom profiles are listed first and can wrap a different executable.
    const matching = profiles?.filter((profile) => profile.hooks === hooks);
    return matching?.find((profile) => profile.id === hooks) ?? matching?.[0];
  };
  const stateOf = (card: ToolCard) => {
    if (busy === "refresh") return "reading";
    return busy === "all" || (busy && card.ids.some((id) => busy.has(id))) ? "checking" : null;
  };
  // One list, so a card keeps what it shows when it moves to or from the favourites.
  const items = (
    [
      ["즐겨찾기", top],
      ["개발 도구", rest("dev")],
      ["에이전트 도구", rest("agent")],
    ] as const
  ).flatMap(([title, group]) =>
    group.length
      ? [
          <h4 key={title}>{title}</h4>,
          ...group.map((card) => (
            <ToolRow
              key={card.id}
              card={card}
              failedAt={failedAt(card.ids[0]!)}
              profile={profileOf(card)}
              busy={stateOf(card)}
              onRecheck={() => void recheck(card.ids)}
            />
          )),
        ]
      : [],
  );
  return (
    <section aria-label="환경 점검">
      <h3>환경 점검</h3>
      <Button disabled={busy !== null} onClick={() => void refresh()}>
        셸 환경 다시 읽기
      </Button>{" "}
      <Button disabled={busy !== null} onClick={() => void recheck()}>
        전체 다시 점검
      </Button>
      {notice && <p role="status">{notice}</p>}
      {error && (
        <p role="status">
          {readMs ? `다시 점검하지 못했습니다. ${clockText(readMs)}의 결과입니다.` : "다시 점검하지 못했습니다."}
        </p>
      )}
      {items}
      {cards.length > 0 && other.length > 0 && <h4>그 밖의 점검</h4>}
      {(other.length > 0 || cards.length === 0) && <DoctorList checks={other} />}
    </section>
  );
}
