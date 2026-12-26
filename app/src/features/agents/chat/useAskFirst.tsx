import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { AgentsError, TrustAnswer } from "../../../rpc/gen/rpc";
import { type Seats, SeatsDialog } from "../delegation/SeatsDialog";
import { StillRunningDialog } from "./StillRunningDialog";
import { TrustDialog } from "./TrustDialog";
import { WidenDialog } from "./WidenDialog";

export interface FirstAnswers {
  trust?: TrustAnswer;
  stopRunning?: true;
  /** `state` of the list the user confirmed: the confirmation holds for that list only. */
  confirmed?: string;
  widen?: true;
}

/**
 * Said when the folder question concerns a new work folder or one that exists: the answer is the
 * project's. `workdir`: the work folder of an existing task, whose files may differ from the project's.
 */
export type AskedWorktree = { workdir?: string };

/** What is said when a changed permission allows more. */
export interface Widening {
  now: string;
  next: string;
  note?: string;
  /** The present permission is one of those that can be chosen, so the two can be compared. */
  known: boolean;
  /** A request waits for its own answer. */
  requests?: boolean;
}

type Refusal<Code> = Extract<AgentsError, { code: Code }>;
type Question =
  | { kind: "seats"; detail: Seats }
  | { kind: "trust"; detail: Refusal<"agents.folder_trust">["detail"] }
  | { kind: "running"; detail: Refusal<"agents.work_running">["detail"] }
  | { kind: "widen"; detail: Widening };
/** `round` counts the questions: each new one takes the focus back to [취소]. `busy`: its answer is on the way. */
type Asked = {
  run: object;
  question: Question;
  verb: string;
  worktree?: AskedWorktree;
  round: number;
  busy: boolean;
};

function questionOf(error: unknown, widen?: Widening): Question | undefined {
  if (!(error instanceof RpcError)) return;
  if (error.code === "agents.seats_full" && error.detail) return { kind: "seats", detail: error.detail as Seats };
  if (error.code === "agents.setting_widens" && widen) return { kind: "widen", detail: widen };
  if (error.code === "agents.folder_trust")
    return { kind: "trust", detail: error.detail as Refusal<"agents.folder_trust">["detail"] };
  if (error.code === "agents.work_running")
    return { kind: "running", detail: error.detail as Refusal<"agents.work_running">["detail"] };
}

/** Asks about a refused request and sends the same request again with the answer. */
export function useAskFirst(): {
  /**
   * Called with no answers first. A refusal with `folder_trust` or `work_running` asks, adds the answer and
   * calls again. `undefined`: the user cancelled. Any other error is thrown on. `worktree`: the request is
   * for a task in a work folder, or starts one in a new work folder. `widen`: the request changes a
   * permission, and only then `setting_widens` asks too.
   */
  run<T>(
    verb: string,
    send: (answers: FirstAnswers) => Promise<T>,
    worktree?: AskedWorktree,
    widen?: Widening,
  ): Promise<T | undefined>;
  asking: boolean;
  dialogs: ReactNode;
} {
  const [asked, setAsked] = useState<Asked>();
  const reply = useRef<(answers?: FirstAnswers) => void>(undefined);
  const drawn = useRef(true);
  const rounds = useRef(0);
  /** Once: a second press finds nobody waiting. */
  const answer = useCallback((answers?: FirstAnswers) => {
    const waiting = reply.current;
    reply.current = undefined;
    waiting?.(answers);
  }, []);
  // A screen that goes away has cancelled, so nothing is answered for a task no longer shown.
  useEffect(() => {
    drawn.current = true;
    return () => {
      drawn.current = false;
      answer();
    };
  }, [answer]);

  const run = async <T,>(
    verb: string,
    send: (answers: FirstAnswers) => Promise<T>,
    worktree?: AskedWorktree,
    widen?: Widening,
  ): Promise<T | undefined> => {
    const mine = {};
    // Of this press only: an answer given before is never sent for a new one.
    let answers: FirstAnswers = {};
    try {
      for (;;) {
        try {
          return await send(answers);
        } catch (error) {
          const question = questionOf(error, widen);
          if (!question) throw error;
          if (!drawn.current) return undefined;
          answer();
          const more = await new Promise<FirstAnswers | undefined>((resolve) => {
            reply.current = resolve;
            setAsked({ run: mine, question, verb, worktree, round: ++rounds.current, busy: false });
          });
          if (!more) return undefined;
          answers = { ...answers, ...more };
          setAsked((now) => now && { ...now, busy: true });
        }
      }
    } finally {
      setAsked((now) => (now?.run === mine ? undefined : now));
    }
  };

  const question = asked?.question;
  const dialogs =
    question?.kind === "seats" ? (
      <SeatsDialog detail={question.detail} onClose={() => answer()} />
    ) : asked && question?.kind === "trust" ? (
      <TrustDialog
        detail={question.detail}
        verb={asked.verb}
        worktree={asked.worktree}
        round={asked.round}
        busy={asked.busy}
        onAnswer={(choice) => answer({ trust: { digest: question.detail.digest, answer: choice } })}
        onCancel={() => answer()}
      />
    ) : asked && question?.kind === "running" ? (
      <StillRunningDialog
        detail={question.detail}
        verb={asked.verb}
        round={asked.round}
        busy={asked.busy}
        onConfirm={() => answer({ stopRunning: true, confirmed: question.detail.state })}
        onCancel={() => answer()}
      />
    ) : asked && question?.kind === "widen" ? (
      <WidenDialog
        detail={question.detail}
        round={asked.round}
        busy={asked.busy}
        onConfirm={() => answer({ widen: true })}
        onCancel={() => answer()}
      />
    ) : null;
  return { run, asking: !!asked, dialogs };
}
