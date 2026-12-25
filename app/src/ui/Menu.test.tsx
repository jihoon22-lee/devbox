import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { Menu } from "./index";

test("a menu with a name has a menu in it that opens with →, closes with ← and is chosen from with Enter", async () => {
  const user = userEvent.setup();
  const [plain, heading, closed] = [vi.fn(), vi.fn(), vi.fn()];
  function Host() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button type="button" onClick={() => setOpen(true)}>
          연 곳
        </button>
        <Menu
          open={open}
          onOpenChange={setOpen}
          at={{ x: 10, y: 10 }}
          label="블록 메뉴"
          onCloseFocus={closed}
          items={[
            {
              label: "유형 바꾸기",
              onSelect: plain,
              items: [
                { label: "본문", onSelect: plain },
                { label: "제목 1단계", onSelect: heading },
              ],
            },
            { label: "삭제", onSelect: plain },
          ]}
        />
      </>
    );
  }
  render(<Host />);
  await user.tab();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("menu", { name: "블록 메뉴" })).toBeInTheDocument();
  const opener = screen.getByRole("menuitem", { name: "유형 바꾸기" });
  await waitFor(() => expect(opener).toHaveFocus());
  expect(opener).toHaveAttribute("aria-haspopup", "menu");
  await user.keyboard("{ArrowRight}");
  const inner = await screen.findByRole("menu", { name: "유형 바꾸기" });
  await waitFor(() => expect(screen.getByRole("menuitem", { name: "본문" })).toHaveFocus());
  // The menu key is released over it.
  expect(fireEvent.contextMenu(inner)).toBe(false);
  await user.keyboard("{ArrowLeft}");
  await waitFor(() => expect(screen.queryByRole("menu", { name: "유형 바꾸기" })).toBeNull());
  expect(opener).toHaveFocus();
  expect(closed).not.toHaveBeenCalled();
  await user.keyboard("{ArrowRight}");
  await waitFor(() => expect(screen.getByRole("menuitem", { name: "본문" })).toHaveFocus());
  await user.keyboard("{ArrowDown}{Enter}");
  await waitFor(() => expect(closed).toHaveBeenCalled());
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(heading).toHaveBeenCalledTimes(1);
  expect(plain).not.toHaveBeenCalled();
  expect(closed).toHaveBeenCalledTimes(1);
});
