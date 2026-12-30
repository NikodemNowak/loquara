import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "bun:test";
import { useState } from "react";

import { ConfirmDialog } from "./ConfirmDialog";

function Example({ onConfirm = () => undefined, danger = true }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen(true)}>Open</button>
      <ConfirmDialog
        open={open}
        title="Delete?"
        message="It is gone for good."
        confirmLabel="Delete"
        cancelLabel="Cancel"
        danger={danger}
        onConfirm={onConfirm}
        onCancel={() => setOpen(false)}
      />
    </>
  );
}

test("a dangerous question starts on the safe answer and keeps focus inside", async () => {
  const user = userEvent.setup();
  render(<Example />);
  await user.click(screen.getByRole("button", { name: "Open" }));
  const cancel = screen.getByRole("button", { name: "Cancel" });
  const confirm = screen.getByRole("button", { name: "Delete" });
  expect(cancel).toHaveFocus();
  await user.tab();
  expect(confirm).toHaveFocus();
  await user.tab();
  expect(cancel).toHaveFocus();
  await user.tab({ shift: true });
  expect(confirm).toHaveFocus();
});

test("Escape cancels and returns focus to where it was", async () => {
  const user = userEvent.setup();
  const onConfirm = vi.fn();
  render(<Example onConfirm={onConfirm} />);
  await user.click(screen.getByRole("button", { name: "Open" }));
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Open" })).toHaveFocus();
  expect(onConfirm).not.toHaveBeenCalled();
});

test("a harmless question starts on the confirming answer", async () => {
  const user = userEvent.setup();
  const onConfirm = vi.fn();
  render(<Example onConfirm={onConfirm} danger={false} />);
  await user.click(screen.getByRole("button", { name: "Open" }));
  await user.keyboard("{Enter}");
  expect(onConfirm).toHaveBeenCalledTimes(1);
});
