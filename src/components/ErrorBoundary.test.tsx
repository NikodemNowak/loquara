import { screen } from "@testing-library/react";
import { expect, spyOn, test } from "bun:test";

import { renderWithI18n } from "../test/renderWithI18n";
import { ErrorBoundary } from "./ErrorBoundary";

test("awaria widoku ma zrozumiały opis, a surowy tekst jest w szczegółach", () => {
  const log = spyOn(console, "error").mockImplementation(() => undefined);
  const Broken = () => {
    throw new Error("undefined is not a function");
  };
  renderWithI18n(
    <ErrorBoundary>
      <Broken />
    </ErrorBoundary>,
  );
  log.mockRestore();
  expect(screen.getByText("Wystąpił nieoczekiwany błąd.")).toBeVisible();
  expect(screen.getByText("undefined is not a function")).not.toBeVisible();
  expect(screen.getByRole("button", { name: "Odśwież aplikację" })).toBeVisible();
});
