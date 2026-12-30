import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, test, vi } from "bun:test";

import { HistoryPage } from "./HistoryPage";
import { adapterStub, recordings, snapshot } from "../../test/fixtures";

import { renderWithI18n } from "../../test/renderWithI18n";

function renderPage(
  adapter = adapterStub(),
  onToast = () => undefined,
  initialSelectedId?: string,
) {
  return renderWithI18n(
    <HistoryPage
      adapter={adapter}
      recordings={recordings}
      initialSelectedId={initialSelectedId}
      onRefresh={async () => undefined}
      onToast={onToast}
    />,
  );
}

describe("historia", () => {
  test("wyszukuje, wybiera i uruchamia akcje dla nagrania", async () => {
    const user = userEvent.setup();
    const pasteTranscript = vi.fn(async () => undefined);
    const retryTranscription = vi.fn(async () => snapshot);
    const adapter = adapterStub({ pasteTranscript, retryTranscription });
    renderPage(adapter);

    await user.type(screen.getByRole("searchbox"), "podsumowanie");
    expect(screen.getByRole("button", { name: /Przygotuj proszę/ })).toBeVisible();
    expect(screen.queryByText("Model chwilowo niedostępny")).not.toBeInTheDocument();

    await user.clear(screen.getByRole("searchbox"));
    await user.click(screen.getByRole("button", { name: /Model chwilowo niedostępny/ }));
    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });
    await user.click(within(inspector).getByRole("button", { name: "Ponów" }));
    expect(retryTranscription).toHaveBeenCalledWith("failed-1");

    await user.click(screen.getByRole("button", { name: /Przygotuj proszę/ }));
    await user.click(within(inspector).getByRole("button", { name: "Wklej" }));
    expect(pasteTranscript).toHaveBeenCalledWith("complete-1");
    // A finished take is offered to run again, not to retry.
    expect(within(inspector).queryByRole("button", { name: "Ponów" })).not.toBeInTheDocument();
    await user.click(within(inspector).getByRole("button", { name: "Przetwórz ponownie" }));
    expect(retryTranscription).toHaveBeenCalledWith("complete-1");
  });

  test("usuwa nagranie dopiero po potwierdzeniu", async () => {
    const user = userEvent.setup();
    const deleteHistory = vi.fn(async () => true);
    renderPage(adapterStub({ deleteHistory }), undefined, "complete-1");
    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });

    await user.click(within(inspector).getByRole("button", { name: "Usuń" }));
    expect(deleteHistory).not.toHaveBeenCalled();
    const dialog = screen.getByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Anuluj" }));
    expect(deleteHistory).not.toHaveBeenCalled();

    await user.click(within(inspector).getByRole("button", { name: "Usuń" }));
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Usuń" }));
    expect(deleteHistory).toHaveBeenCalledWith("complete-1");
  });

  test("pokazuje brak transkrypcji i pozwala uruchomić ją ponownie", async () => {
    const emptyCompleted = {
      id: "complete-empty",
      createdAt: 1_786_000_400_000,
      durationMs: 5_000,
      status: "completed" as const,
      text: "",
      model: "parakeet",
      audioPath: "C:\\Mow\\complete-empty.wav",
      sourceApp: null,
      error: null,
      peaks: null,
    };
    const retryTranscription = vi.fn(async () => snapshot);
    renderWithI18n(
      <HistoryPage
        adapter={adapterStub({ retryTranscription })}
        recordings={[emptyCompleted]}
        onRefresh={async () => undefined}
        onToast={() => undefined}
      />,
    );

    expect(screen.getByRole("button", { name: /Brak transkrypcji/ })).toBeVisible();
    expect(
      screen.getByText("Transkrypcja jest pusta. Możesz uruchomić ją ponownie."),
    ).toBeVisible();

    await userEvent.click(screen.getByRole("button", { name: "Ponów" }));
    expect(retryTranscription).toHaveBeenCalledWith("complete-empty");
  });

  test("pozwala ponowić anulowane nagranie z zapisanym audio", async () => {
    const cancelled = {
      id: "cancelled-1",
      createdAt: 1_786_000_500_000,
      durationMs: 20_000,
      status: "cancelled" as const,
      text: null,
      model: null,
      audioPath: "C:\\Mow\\cancelled-1.wav",
      sourceApp: null,
      error: null,
      peaks: null,
    };
    const retryTranscription = vi.fn(async () => snapshot);
    renderWithI18n(
      <HistoryPage
        adapter={adapterStub({ retryTranscription })}
        recordings={[cancelled]}
        onRefresh={async () => undefined}
        onToast={() => undefined}
      />,
    );

    await userEvent.click(screen.getByRole("button", { name: "Ponów" }));
    expect(retryTranscription).toHaveBeenCalledWith("cancelled-1");
  });

  test("wyjaśnia brak ponowienia nagrania bez zapisanego audio", async () => {
    const failedNoAudio = {
      id: "failed-no-audio",
      createdAt: 1_786_000_300_000,
      durationMs: 0,
      status: "failed" as const,
      text: null,
      model: null,
      audioPath: null,
      sourceApp: null,
      error: "Previous dictation was interrupted before audio finalization.",
      peaks: null,
    };
    renderWithI18n(
      <HistoryPage
        adapter={adapterStub()}
        recordings={[failedNoAudio]}
        onRefresh={async () => undefined}
        onToast={() => undefined}
      />,
    );

    expect(await screen.findByText("Nie można ponowić — brak zapisanego audio")).toBeVisible();
    expect(
      screen.getByText("Poprzednie dyktowanie przerwano przed zapisaniem audio."),
    ).toBeVisible();
  });

  test("blokuje usuwanie aktywnego nagrania", async () => {
    renderPage();
    await userEvent.click(screen.getByRole("button", { name: /Aktywne nagranie/ }));
    expect(
      within(screen.getByRole("complementary")).getByRole("button", { name: "Usuń" }),
    ).toBeDisabled();
  });

  test("pokazuje błąd akcji i zachowuje wybrane nagranie", async () => {
    const onToast = vi.fn();
    const adapter = adapterStub({
      pasteTranscript: vi.fn(async () => {
        throw new Error("Schowek niedostępny");
      }),
    });
    renderPage(adapter, onToast);

    await userEvent.click(screen.getByRole("button", { name: /Przygotuj proszę/ }));
    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });
    await userEvent.click(within(inspector).getByRole("button", { name: "Wklej" }));

    expect(onToast).toHaveBeenCalledWith(expect.stringContaining("Schowek niedostępny"), "error");
    expect(within(inspector).getByText("Przygotuj proszę podsumowanie spotkania.")).toBeVisible();
    expect(within(inspector).getByRole("button", { name: "Wklej" })).toBeEnabled();
  });

  test("chroni kopiowanie, pokazuje stan pracy i normalizuje odrzucenie schowka", async () => {
    let rejectCopy!: (reason: unknown) => void;
    const writeText = vi.fn(
      () =>
        new Promise<void>((_, reject) => {
          rejectCopy = reject;
        }),
    );
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    const onToast = vi.fn();
    renderPage(adapterStub(), onToast);

    await userEvent.click(screen.getByRole("button", { name: /Przygotuj proszę/ }));
    await userEvent.click(screen.getByRole("button", { name: "Kopiuj" }));
    expect(screen.getByRole("button", { name: "Kopiuję…" })).toBeDisabled();
    rejectCopy({ error: { message: "Brak dostępu do schowka" } });

    expect(await screen.findByRole("button", { name: "Kopiuj" })).toBeEnabled();
    expect(onToast).toHaveBeenCalledWith(
      expect.stringContaining("Brak dostępu do schowka"),
      "error",
    );
    expect(writeText).toHaveBeenCalledWith("Przygotuj proszę podsumowanie spotkania.");
  });

  test("otwiera wskazane nagranie zamiast pierwszego z listy", () => {
    renderPage(adapterStub(), () => undefined, "complete-1");

    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });
    expect(within(inspector).getByText("Przygotuj proszę podsumowanie spotkania.")).toBeVisible();
    expect(screen.getByRole("button", { name: /Przygotuj proszę/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    expect(screen.getByRole("button", { name: /Model chwilowo niedostępny/ })).not.toHaveAttribute(
      "aria-current",
    );
  });

  test("nie wczytuje audio przy montowaniu inspektora", () => {
    const getRecordingAudio = vi.fn(async () => new Uint8Array(0));
    renderPage(adapterStub({ getRecordingAudio }), () => undefined, "complete-1");

    expect(screen.getByRole("complementary", { name: "Szczegóły nagrania" })).toBeVisible();
    expect(getRecordingAudio).not.toHaveBeenCalled();
  });
});
