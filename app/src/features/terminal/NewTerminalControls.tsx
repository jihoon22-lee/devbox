import { ChevronDown, Plus } from "lucide-react";
import { useState } from "react";
import { useRpcQuery } from "../../rpc/query";
import { Button, Dialog, EmptyState, ErrorState, Kbd, Menu, type MenuItem } from "../../ui";
import s from "./NewTerminalControls.module.css";
import { chooseNewTerminalFolder, openNewTerminal, useNewTerminal } from "./newTerminal";

/** [새 터미널] and its menu in the title bar, so every section has them. */
export function NewTerminalControls() {
  const busy = useNewTerminal((state) => state.busy);
  // Profiles are read on the first opening of the menu, not with every screen.
  const [opened, setOpened] = useState(false);
  const profiles = useRpcQuery("terminal.profiles", {}, { enabled: opened });
  const [zellijOpen, setZellijOpen] = useState(false);
  const zellij = useRpcQuery("terminal.zellij_list", {}, { enabled: zellijOpen });
  // Reading again after a failure turns the query back to pending: the retry row stays.
  const failed = profiles.isError || (!profiles.data && profiles.errorUpdateCount > 0);
  const items: MenuItem[] = [
    { label: "홈에서 열기", disabled: busy, onSelect: () => void openNewTerminal({ at: "home" }) },
    { label: "폴더 선택…", disabled: busy, afterClose: true, onSelect: () => chooseNewTerminalFolder() },
    ...(profiles.data?.items.map((profile) => ({
      label: profile.name,
      disabled: busy,
      onSelect: () => void openNewTerminal({ command: profile.command, label: profile.name }),
    })) ?? []),
    // Holds the profiles' place, so the last item does not move under the pointer.
    ...(!profiles.data && !failed ? [{ label: "프로필 불러오는 중…", disabled: true, onSelect: () => {} }] : []),
    ...(failed ? [{ label: "프로필 다시 불러오기", onSelect: () => void profiles.refetch() }] : []),
    { label: "기존 zellij 세션에 붙기", disabled: busy, afterClose: true, onSelect: () => setZellijOpen(true) },
  ];
  return (
    <div className={s.controls}>
      {/* `aria-disabled`, as `disabled` takes the focus away; presses while busy are ignored. */}
      <Button
        variant="ghost"
        size="sm"
        aria-disabled={busy || undefined}
        aria-label="새 터미널"
        onClick={() => void openNewTerminal()}
      >
        <Plus size={14} aria-hidden="true" />
        <span className={s.text}>새 터미널</span>
        <Kbd keys={["Ctrl", "Shift", "T"]} />
      </Button>
      <Menu
        trigger={
          <Button variant="ghost" size="sm" aria-disabled={busy || undefined} aria-label="새 터미널 메뉴">
            <ChevronDown size={14} aria-hidden="true" />
          </Button>
        }
        onOpenChange={(open) => open && setOpened(true)}
        items={items}
      />
      <Dialog
        open={zellijOpen}
        onOpenChange={setZellijOpen}
        title="기존 zellij 세션에 붙기"
        footer={<Button onClick={() => setZellijOpen(false)}>닫기</Button>}
      >
        {zellij.isError ? (
          <ErrorState
            title="zellij 목록을 불러오지 못했습니다"
            action={<Button onClick={() => void zellij.refetch()}>다시 시도</Button>}
          />
        ) : !zellij.data ? (
          <p role="status">zellij 세션을 불러오고 있습니다</p>
        ) : !zellij.data.items.length ? (
          <EmptyState title="zellij 세션이 없습니다" />
        ) : (
          zellij.data.items.map((name) => (
            <Button
              key={name}
              disabled={busy}
              onClick={() => {
                // Close first: the folder dialog, a message or the new pane takes over.
                setZellijOpen(false);
                void openNewTerminal({ attachZellij: name });
              }}
            >
              {name}
            </Button>
          ))
        )}
      </Dialog>
    </div>
  );
}
