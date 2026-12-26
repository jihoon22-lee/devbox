import type { AgentHistoryEntry } from "../../../rpc/gen/rpc";
import { openTarget } from "../../../workbench/open";
import agents from "../Agents.module.css";
import { forgetJump, jumpTo } from "../chat/useJumpTo";
import s from "./History.module.css";
import { closedText, howText, inOneLine, PART, pieces } from "./historyText";

/** The task is only looked at: the next one may take its tab. A found row of the conversation is gone to. */
function open({ id, found }: AgentHistoryEntry) {
  if (!openTarget({ kind: "agent", id }, { place: "preview" })) return;
  if (found && found.position !== null) jumpTo(id, found.position);
  else forgetJump();
}

export function HistoryRow({
  entry,
  place,
  tool,
  chosen,
  disabled,
  ordinal,
  onChoose,
}: {
  entry: AgentHistoryEntry;
  place: string;
  tool: string;
  chosen: boolean;
  disabled: boolean;
  ordinal: number;
  onChoose(id: string, chosen: boolean): void;
}) {
  const { id, title, mode, closedMs, closedHow, found } = entry;
  return (
    <div className={s.line}>
      <label className={s.choice}>
        <input
          type="checkbox"
          disabled={disabled}
          aria-label={`${inOneLine(title)} 선택 · ${inOneLine(place)} · ${closedText(closedMs)} · ${ordinal}번째`}
          checked={chosen}
          onChange={(event) => onChoose(id, event.target.checked)}
        />
      </label>
      <button type="button" className={s.row} data-history={id} onClick={() => open(entry)}>
        <strong className={s.title}>{inOneLine(title)}</strong>{" "}
        <span className={s.facts}>
          <span className={s.place}>{inOneLine(place)}</span>
          <span className={s.tool}>
            {" · "}
            {tool}
            {mode === "cli" && (
              <>
                {" "}
                <small className={agents.mode}>터미널</small>
              </>
            )}
          </span>
          <span>{` · ${closedText(closedMs)} · ${howText(closedHow)}`}</span>
        </span>
        {found && (
          <>
            {" "}
            <span className={s.found}>
              <small className={s.part}>{PART[found.part]}</small>{" "}
              <span data-found={found.part}>
                {pieces(found.text, found.ranges).map(({ text, hit }, index) =>
                  hit ? <mark key={index}>{text}</mark> : text,
                )}
              </span>
            </span>
          </>
        )}
      </button>
    </div>
  );
}
