import { create } from "zustand";
export interface Command {
  id: string;
  label: string;
  keys?: string[];
  /** A command with a bound target must be reselected if the target changes or disappears. */
  targetId?: string;
  /** If the selected command disappears, only allow a fallback from this group. */
  fallbackGroup?: string;
  /** Runs only while the pane that was active when the palette opened still is. */
  pane?: true;
  run: () => void;
}
interface Commands {
  items: Map<string, Command>;
  register: (command: Command) => () => void;
  list: () => Command[];
}
export const useCommands = create<Commands>((set, get) => ({
  items: new Map(),
  list: () => [...get().items.values()],
  register: (command) => {
    const owned = { ...command };
    set({ items: new Map(get().items).set(command.id, owned) });
    return () => {
      if (get().items.get(command.id) !== owned) return;
      const items = new Map(get().items);
      items.delete(command.id);
      set({ items });
    };
  },
}));

function sameCommand(a: Command, b: Command) {
  if (a === b) return true;
  if (a.label !== b.label || a.run !== b.run || a.targetId !== b.targetId) return false;
  if (a.fallbackGroup !== b.fallbackGroup || a.pane !== b.pane) return false;
  const keys = b.keys;
  if (!a.keys || !keys) return a.keys === keys;
  return a.keys.length === keys.length && a.keys.every((key, i) => key === keys[i]);
}

function entryFor(old: Command | undefined, command: Command) {
  return old && sameCommand(old, command) ? old : { ...command, keys: command.keys?.slice() };
}

/** One owner's ordered registrations. Updating or clearing the group never evicts a newer registration. */
export function createCommandGroup() {
  let owned = new Map<string, Command>();

  // Usually just a label changed. Check order and ownership before committing any edits.
  function updateSameOrder(commands: readonly Command[], current: Map<string, Command>) {
    if (owned.size !== commands.length) return false;
    const changed: Command[] = [];
    let index = 0;
    for (const old of owned.values()) {
      const command = commands[index++]!;
      if (old.id !== command.id || current.get(old.id) !== old) return false;
      const entry = entryFor(old, command);
      if (entry !== old) changed.push(entry);
    }
    if (changed.length) {
      const items = new Map(current);
      for (const entry of changed) {
        owned.set(entry.id, entry);
        items.set(entry.id, entry);
      }
      useCommands.setState({ items });
    }
    return true;
  }

  function replace(commands: readonly Command[]) {
    const current = useCommands.getState().items;
    if (updateSameOrder(commands, current)) return;
    const previous = owned;
    const next = new Map<string, Command>();
    for (const command of commands) {
      // Map.set keeps the first position and the last value for duplicate ids, like register.
      next.set(command.id, entryFor(previous.get(command.id), command));
    }

    // Keep track of shadowed ids too, so later updates don't mistake them for new registrations.
    const visible: Command[] = [];
    for (const [id, command] of next) {
      if (!previous.has(id) || !current.has(id) || current.get(id) === previous.get(id)) visible.push(command);
    }
    const isSlot = (id: string, command: Command) =>
      previous.get(id) === command || (!previous.has(id) && next.has(id));
    let slots = 0;
    let unchanged = true;
    for (const [id, command] of current) {
      if (!isSlot(id, command)) continue;
      if (visible[slots] !== command) unchanged = false;
      slots++;
    }
    owned = next;
    if (unchanged && visible.length === slots) return;

    // Preserve other commands' relative positions, growing at this owner's last slot.
    const items = new Map<string, Command>();
    let index = 0;
    function insertUntil(end: number) {
      while (index < end && index < visible.length) {
        const command = visible[index++]!;
        items.set(command.id, command);
      }
    }
    for (const [id, command] of current) {
      if (isSlot(id, command)) {
        slots--;
        insertUntil(slots === 0 ? visible.length : index + 1);
      } else items.set(id, command);
    }
    insertUntil(visible.length);
    useCommands.setState({ items });
  }

  return { get: (id: string) => owned.get(id), replace, clear: () => replace([]) };
}
