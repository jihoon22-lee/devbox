/** The state of the window "노트로 보내기". Nothing here asks the daemon. */
import type { DiskRev, InsertNote, InsertPlace } from "../../rpc/gen/rpc";
import { sameRev } from "../documents/machine";
import { titleProblem } from "./notePaths";

/** What the daemon answered for a place, and the user sees. */
export interface Seen {
  vault: string;
  place: InsertPlace;
  text: string;
  path: string;
  rev: DiskRev | null;
  masked: number;
}
export interface Problem {
  code: string;
  detail?: unknown;
  diagnosticId?: string;
}
export interface SendState {
  step: "looking" | "ready" | "sending" | "unsure" | "done";
  /** The chosen place, and the text of the field. */
  place: InsertPlace;
  text: string;
  seen?: Seen;
  /** The request that was sent. It stays as it is until its result is known. */
  asked?: InsertNote;
  problem?: Problem;
  /** A lost request belongs to a previous daemon. Only look up its outcome. */
  detached?: boolean;
}

/** No place: no note is chosen yet, or the last answer is of no use any more. */
export const NOWHERE: InsertPlace = { kind: "existing", path: "" };
/** The `code` for a preview that says something else than what was shown. No daemon answers it. */
export const CHANGED = "changed";
export const SECRET_TITLE = "notes.insert_title_has_secret";
export const VAULT_CHANGED = "notes.insert_vault_changed";

const samePlace = (a: InsertPlace, b: InsertPlace): boolean =>
  a.kind === "new"
    ? b.kind === "new" && a.folder === b.folder && a.title === b.title && a.template === b.template
    : b.kind === "existing" && a.path === b.path;

/** Whether the daemon can be asked about the place. */
export const complete = (place: InsertPlace): boolean =>
  place.kind === "new" ? !titleProblem(place.title) : place.path !== "";

/** The place on the screen is the one that was answered. */
export const placed = ({ seen, place }: SendState): boolean =>
  !!seen && complete(place) && samePlace(seen.place, place);

/** The chosen place and the text of the field are what was shown. */
export function agreed(state: SendState): boolean {
  return placed(state) && state.text === state.seen?.text;
}

export const canSend = (state: SendState): boolean => state.step === "ready" && placed(state) && !!state.text.trim();

/** The daemon takes blank lines at the end away. */
const ended = (text: string) => text.replace(/\n\s*$/, "");

/** The new preview says what was on the screen: the text, the path and the version. */
export function sameSeen(shown: Seen, next: Seen): boolean {
  return (
    shown.vault === next.vault &&
    ended(shown.text) === ended(next.text) &&
    shown.path === next.path &&
    sameRev(shown.rev, next.rev)
  );
}

const NOT_WRITTEN: ReadonlySet<string> = new Set([
  "secrets_locked",
  "notes.insert_target_changed",
  "notes.insert_has_secret",
  SECRET_TITLE,
  VAULT_CHANGED,
  "notes.not_found",
  "notes.exists",
  "notes.not_writable",
  "notes.open_unsaved",
  "notes.busy",
  "notes.too_large",
  "notes.invalid_input",
  "notes.invalid_name",
  "notes.invalid_template",
  "notes.out_of_vault",
  "notes.conflict",
  "notes.disabled",
  "notes.through_link",
]);
/** An error that says for sure that nothing was written. After any other one it is not known. */
export function notWritten(code: string): boolean {
  return NOT_WRITTEN.has(code);
}
/** Answered before the daemon looks at what became of an earlier request. */
const BEFORE_THE_RECORD: ReadonlySet<string> = new Set(["notes.busy", "notes.disabled"]);

/** The request for exactly what was shown. */
export function requestOf({ place, path, rev, text, vault }: Seen, operationId: string): InsertNote {
  return {
    vault,
    checkOnly: false,
    target: place.kind === "new" ? place : { kind: "existing", path, rev: rev! },
    text,
    operationId,
  };
}

export const opened = (place: InsertPlace): SendState => ({ step: "looking", place, text: "" });

export type SendEvent =
  | { type: "place"; place: InsertPlace }
  | { type: "text"; text: string }
  /** A preview was asked for again, the answer to one came, or its failure. */
  | { type: "reset" }
  | { type: "look" }
  | { type: "seen"; seen: Seen }
  | { type: "unseen"; problem: Problem }
  /** The preview before sending a changed text, and its answer when that says something else. */
  | { type: "check" }
  | { type: "differs"; seen: Seen }
  | { type: "send"; asked: InsertNote; seen?: Seen }
  | { type: "done" }
  | { type: "failed"; problem: Problem }
  /** [다시 작성] after an unknown result. */
  | { type: "rewrite" };

function chooseAgain(state: SendState): SendState {
  return {
    step: "ready",
    text: state.text,
    place: NOWHERE,
    seen: state.seen && { ...state.seen, place: NOWHERE, vault: "" },
    problem: { code: VAULT_CHANGED },
  };
}

export function stepOf(state: SendState, event: SendEvent): SendState {
  if ((event.type === "seen" || event.type === "differs") && state.seen?.vault && state.seen.vault !== event.seen.vault)
    return chooseAgain(state);
  if (event.type === "unseen" || event.type === "failed") {
    if (event.problem.code === VAULT_CHANGED) return chooseAgain(state);
    if (event.problem.code === SECRET_TITLE && state.place.kind === "new")
      return {
        ...state,
        step: "ready",
        asked: undefined,
        place: { ...state.place, title: "[REDACTED]" },
        seen: state.seen && { ...state.seen, place: NOWHERE },
        problem: event.problem,
      };
  }
  switch (event.type) {
    case "reset":
      return state.asked ? { ...state, step: "unsure", detached: true } : chooseAgain(state);
    case "place":
      return { ...state, place: event.place, step: complete(event.place) ? "looking" : "ready", problem: undefined };
    case "text":
      return { ...state, text: event.text };
    case "look":
      return { ...state, step: "looking", problem: undefined };
    case "seen": {
      const { seen } = event;
      // Only the first answer fills the field. A later one was given the masked text and finds nothing in it.
      if (!state.seen) return { ...state, step: "ready", text: seen.text, seen };
      return { ...state, step: "ready", seen: { ...seen, masked: state.seen.masked } };
    }
    case "unseen":
      return {
        ...state,
        step: "ready",
        seen: state.seen && { ...state.seen, place: NOWHERE },
        problem: event.problem,
      };
    case "check":
      return { ...state, step: "sending", problem: undefined };
    case "differs": {
      const seen = { ...event.seen, masked: (state.seen?.masked ?? 0) + event.seen.masked };
      return { ...state, step: "ready", text: seen.text, seen, problem: { code: CHANGED } };
    }
    case "send": {
      const seen = event.seen ?? state.seen;
      return { ...state, step: "sending", seen, asked: event.asked, problem: undefined };
    }
    case "done":
      return { ...state, step: "done" };
    case "failed": {
      const { problem } = event;
      const unknown = !notWritten(problem.code) || (state.step === "unsure" && BEFORE_THE_RECORD.has(problem.code));
      if (unknown) return { ...state, step: "unsure", problem };
      return { ...state, step: "looking", asked: undefined, problem };
    }
    case "rewrite":
      if (state.detached) return chooseAgain(state);
      // Should the lost request have been written, the old version makes the daemon refuse the next one. A new
      // note has none: it is looked at again, and its path says whether another one is there by now.
      return {
        ...state,
        step: state.place.kind === "new" ? "looking" : "ready",
        asked: undefined,
        problem: undefined,
      };
  }
}
