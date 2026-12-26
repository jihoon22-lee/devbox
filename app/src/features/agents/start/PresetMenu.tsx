import { ChevronDown } from "lucide-react";
import { useState } from "react";
import type { AgentPreset, ToolProfile } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { Button, Menu } from "../../../ui";
import type { MenuItem } from "../../../ui/Menu";
import { shown } from "../chat/unseen";
import { NO_TOOL, type StartValues } from "./chatMode";
import { SavePreset, useStartText } from "./SavePreset";

/** [시작 프로필]: the saved ones to start with, and a place to save the present values. */
export function PresetMenu({
  profiles,
  values,
  disabled,
  onPick,
}: {
  profiles: ToolProfile[];
  /** What the form holds. `undefined`: the tool is still asked how it can run. */
  values: StartValues | undefined;
  disabled: boolean;
  onPick(preset: AgentPreset): void;
}) {
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState<StartValues>();
  // Nothing tells of a change in another window, so every opening reads them again.
  const list = useRpcQuery("agents.presets", {}, { enabled: open, staleTime: 0 });
  const text = useStartText(profiles);
  const items: MenuItem[] = (list.data?.items ?? []).map((preset) => {
    const missing = !profiles.some(({ id }) => id === preset.profile);
    return {
      id: preset.id,
      label: shown(preset.name),
      note: missing ? NO_TOOL : text(preset),
      disabled: missing,
      onSelect: () => onPick(preset),
    };
  });
  const none = () => {};
  if (list.error) {
    const { code, detail, diagnosticId } = list.error;
    items.push(
      {
        label: "시작 프로필을 불러오지 못했습니다",
        note: messageText(code, detail, diagnosticId),
        disabled: true,
        onSelect: none,
      },
      { id: "again", label: "다시 시도", stay: true, onSelect: () => void list.refetch() },
    );
  } else if (!list.data)
    items.push({ id: "wait", label: "시작 프로필을 불러오는 중…", disabled: true, onSelect: none });
  items.push({
    id: "save",
    label: "지금 값을 저장…",
    note: values ? undefined : "도구를 확인하는 중…",
    disabled: !values,
    // The dialog takes the focus once the menu has given it back.
    afterClose: true,
    onSelect: () => setSaving(values),
  });
  return (
    <>
      <Menu
        open={open && !disabled}
        // Not remembered while it waits: it would open by itself afterwards.
        onOpenChange={(next) => setOpen(next && !disabled)}
        trigger={
          <Button aria-disabled={disabled || undefined}>
            시작 프로필
            <ChevronDown size={14} aria-hidden="true" />
          </Button>
        }
        items={items}
      />
      {saving && <SavePreset values={saving} profiles={profiles} onClose={() => setSaving(undefined)} />}
    </>
  );
}
