import { useCommands } from "../../../shell/commands";
import { receiveMainNavigation } from "../../../shell/openMain";
import { useAgentsUi } from "../ui";

afterEach(() => useAgentsUi.getState().setCreating(false));
const send = (detail: unknown) =>
  window.dispatchEvent(new CustomEvent("devbox://open-main", { detail, cancelable: true }));

test("the shell a popout sends opens the form for that shell, and a wrong value does nothing", () => {
  const show = vi.fn();
  const stop = receiveMainNavigation(show, vi.fn());
  try {
    for (const newAgent of [{ kind: "terminal", id: "no spaces" }, { kind: "folder", path: "relative" }, 3, undefined])
      send({ newAgent });
    expect(useAgentsUi.getState().creating).toBe(false);
    send({ newAgent: { kind: "terminal", id: "t1" } });
    expect(useAgentsUi.getState()).toMatchObject({ creating: true, source: { kind: "terminal", id: "t1" } });
    expect(show).toHaveBeenCalledTimes(1);
    useAgentsUi.getState().setCreating(false);
    send({ newAgent: null });
    expect(useAgentsUi.getState()).toMatchObject({ creating: true, source: null });
  } finally {
    stop();
  }
});

test("the plain command name is still taken and runs the command of this window", () => {
  const run = vi.fn();
  const remove = useCommands.getState().register({ id: "agents.new", label: "새 에이전트 작업", run });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  try {
    send("agents.new");
    expect(run).toHaveBeenCalledTimes(1);
  } finally {
    stop();
    remove();
  }
});
