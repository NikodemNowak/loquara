import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, test, vi } from "bun:test";

import { HistoryPage } from "./HistoryPage";
import { adapterStub, historyPage, recordings, snapshot } from "../../test/fixtures";
import type { AppAdapter } from "../../lib/tauri";
import type { HistoryQuery, Recording } from "../../lib/types";

import { renderWithI18n } from "../../test/renderWithI18n";

async function renderPage(
  overrides: Partial<AppAdapter> = {},
  {
    items = recordings,
    onToast = () => undefined,
    initialSelectedId,
  }: { items?: Recording[]; onToast?: () => void; initialSelectedId?: string } = {},
) {
  const adapter = adapterStub({
    listHistory: async (query) => historyPage(items, query),
    ...overrides,
  });
  const page = (revision = 0) => (
    <HistoryPage
      adapter={adapter}
      revision={revision}
      initialSelectedId={initialSelectedId}
      onChanged={async () => undefined}
      onToast={onToast}
    />
  );
  const view = renderWithI18n(page());
  await waitFor(() => expect(screen.queryByText("Wczytuję historię…")).toBeNull());
  return { ...view, adapter, reload: (revision: number) => view.rerender(page(revision)) };
}

const manyNotes = (count: number): Recording[] =>
  Array.from({ length: count }, (_, index) => ({
    ...recordings[2],
    id: `note-${index}`,
    createdAt: recordings[2].createdAt - index * 60_000,
    text: `Notatka numer ${index}.`,
  }));

describe("historia", () => {
  test("wyszukuje, wybiera i uruchamia akcje dla nagrania", async () => {
    const user = userEvent.setup();
    const pasteTranscript = vi.fn(async () => undefined);
    const retryTranscription = vi.fn(async () => snapshot);
    await renderPage({ pasteTranscript, retryTranscription });

    await user.type(screen.getByRole("searchbox"), "podsumowanie");
    expect(screen.getByRole("button", { name: /Przygotuj proszę/ })).toBeVisible();
    await waitFor(() =>
      expect(screen.queryByText(/Nie udało się wczytać modelu/)).not.toBeInTheDocument(),
    );

    await user.clear(screen.getByRole("searchbox"));
    await user.click(await screen.findByRole("button", { name: /Nie udało się wczytać modelu/ }));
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
    await renderPage({ deleteHistory }, { initialSelectedId: "complete-1" });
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
    await renderPage({ retryTranscription }, { items: [emptyCompleted] });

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
    await renderPage({ retryTranscription }, { items: [cancelled] });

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
    await renderPage({}, { items: [failedNoAudio] });

    expect(await screen.findByText("Nie można ponowić — brak zapisanego audio")).toBeVisible();
    expect(
      within(screen.getByRole("complementary")).getByText(
        "Poprzednie dyktowanie przerwano przed zapisaniem audio.",
      ),
    ).toBeVisible();
  });

  test("blokuje usuwanie aktywnego nagrania", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("button", { name: /Aktywne nagranie/ }));
    expect(
      within(screen.getByRole("complementary")).getByRole("button", { name: "Usuń" }),
    ).toBeDisabled();
  });

  test("pokazuje błąd akcji i zachowuje wybrane nagranie", async () => {
    const onToast = vi.fn();
    await renderPage(
      {
        pasteTranscript: async () => {
          throw "[paste_failed] target closed";
        },
      },
      { onToast },
    );

    await userEvent.click(screen.getByRole("button", { name: /Przygotuj proszę/ }));
    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });
    await userEvent.click(within(inspector).getByRole("button", { name: "Wklej" }));

    expect(onToast).toHaveBeenCalledWith(
      expect.stringContaining("Nie udało się wkleić tekstu"),
      "error",
      "[paste_failed] target closed",
    );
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
    await renderPage({}, { onToast });

    await userEvent.click(screen.getByRole("button", { name: /Przygotuj proszę/ }));
    await userEvent.click(screen.getByRole("button", { name: "Kopiuj" }));
    expect(screen.getByRole("button", { name: "Kopiuję…" })).toBeDisabled();
    rejectCopy(new DOMException("Write permission denied.", "NotAllowedError"));

    expect(await screen.findByRole("button", { name: "Kopiuj" })).toBeEnabled();
    expect(onToast).toHaveBeenCalledWith(
      expect.stringContaining("Schowek jest zajęty lub niedostępny"),
      "error",
      expect.stringContaining("Write permission denied."),
    );
    expect(writeText).toHaveBeenCalledWith("Przygotuj proszę podsumowanie spotkania.");
  });

  test("otwiera wskazane nagranie zamiast pierwszego z listy", async () => {
    await renderPage({}, { initialSelectedId: "complete-1" });

    const inspector = screen.getByRole("complementary", { name: "Szczegóły nagrania" });
    expect(within(inspector).getByText("Przygotuj proszę podsumowanie spotkania.")).toBeVisible();
    expect(screen.getByRole("button", { name: /Przygotuj proszę/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    expect(
      screen.getByRole("button", { name: /Nie udało się wczytać modelu/ }),
    ).not.toHaveAttribute("aria-current");
  });

  test("nie wczytuje audio przy montowaniu inspektora", async () => {
    const getRecordingAudio = vi.fn(async () => new Uint8Array(0));
    await renderPage({ getRecordingAudio }, { initialSelectedId: "complete-1" });

    expect(screen.getByRole("complementary", { name: "Szczegóły nagrania" })).toBeVisible();
    expect(getRecordingAudio).not.toHaveBeenCalled();
  });

  test("szuka w całej bazie, a nie tylko wśród wczytanych notatek", async () => {
    const items = manyNotes(120);
    const listHistory = vi.fn(async (query: HistoryQuery) => historyPage(items, query));
    await renderPage({ listHistory });
    expect(screen.queryByText("Notatka numer 117.")).toBeNull();

    await userEvent.type(screen.getByRole("searchbox"), "numer 117");

    expect(await screen.findByRole("button", { name: "Notatka numer 117." })).toBeVisible();
    expect(screen.queryByRole("button", { name: "Notatka numer 0." })).toBeNull();
    expect(listHistory).toHaveBeenLastCalledWith(expect.objectContaining({ search: "numer 117" }));
  });

  test("filtr statusu trafia do bazy", async () => {
    const listHistory = vi.fn(async (query: HistoryQuery) => historyPage(recordings, query));
    await renderPage({ listHistory });
    await userEvent.click(screen.getByRole("combobox"));
    await userEvent.click(await screen.findByRole("option", { name: "Nieudane" }));
    await waitFor(() => expect(screen.queryByText(/Przygotuj proszę/)).toBeNull());
    expect(listHistory).toHaveBeenLastCalledWith(expect.objectContaining({ status: "failed" }));
  });

  test("dowczytuje starsze notatki bez powtórzeń i zachowuje je po odświeżeniu", async () => {
    let items = manyNotes(120);
    const { reload } = await renderPage({
      listHistory: async (query) => historyPage(items, query),
    });
    const rows = () => screen.getAllByRole("button", { name: /^Notatka numer/ });
    expect(rows()).toHaveLength(50);

    // Nowe nagranie przesuwa strony w bazie o jeden wiersz.
    items = [
      { ...items[0], id: "new", text: "Notatka numer nowa.", createdAt: Date.now() },
      ...items,
    ];
    await userEvent.click(screen.getByRole("button", { name: "Wczytaj starsze" }));
    await waitFor(() => expect(rows()).toHaveLength(99));

    reload(1);
    expect(await screen.findByRole("button", { name: "Notatka numer nowa." })).toBeVisible();
    expect(rows()).toHaveLength(99);
    await userEvent.click(screen.getByRole("button", { name: "Wczytaj starsze" }));
    await waitFor(() => expect(rows()).toHaveLength(121));
    expect(screen.queryByRole("button", { name: "Wczytaj starsze" })).toBeNull();
  });

  test("spóźniona odpowiedź na poprzednie wyszukiwanie nie nadpisuje nowszej", async () => {
    let answerSlow!: (items: Recording[]) => void;
    await renderPage({
      listHistory: (query) =>
        query.search === "model"
          ? new Promise((resolve) => (answerSlow = resolve))
          : Promise.resolve(historyPage(recordings, query)),
    });
    const box = screen.getByRole("searchbox");
    fireEvent.change(box, { target: { value: "model" } });
    await waitFor(() => expect(answerSlow).toBeTypeOf("function"));
    fireEvent.change(box, { target: { value: "podsumowanie" } });
    await waitFor(() => expect(screen.queryByText(/Nie udało się wczytać modelu/)).toBeNull());
    await act(async () => answerSlow(historyPage(recordings, { search: "model" })));
    expect(screen.queryByText(/Nie udało się wczytać modelu/)).toBeNull();
    expect(screen.getByRole("button", { name: /Przygotuj proszę/ })).toBeVisible();
  });

  test("błąd wczytywania nie udaje pustej historii i daje się ponowić", async () => {
    let broken = true;
    await renderPage({
      listHistory: async (query) => {
        if (broken) throw "[storage_failed] database is locked";
        return historyPage(recordings, query);
      },
    });
    expect(screen.getByText("Nie udało się wczytać historii")).toBeVisible();
    expect(screen.queryByText("Nic tu nie ma")).toBeNull();
    broken = false;
    await userEvent.click(screen.getByRole("button", { name: "Spróbuj ponownie" }));
    expect(await screen.findByRole("button", { name: /Przygotuj proszę/ })).toBeVisible();
  });

  test("czyści nieudane nagrania także spoza wczytanej strony", async () => {
    await renderPage({ countHistory: async () => 7 }, { items: [recordings[2]] });
    await userEvent.click(await screen.findByRole("button", { name: "Wyczyść błędy" }));
    expect(screen.getByRole("alertdialog")).toHaveTextContent("7 nieudanych");
  });

  test("dzieli listę nagłówkami dni", async () => {
    const now = Date.now();
    const at = (id: string, createdAt: number) => ({ ...recordings[2], id, createdAt });
    await renderPage(
      {},
      { items: [at("a", now), at("b", now - 1), at("c", now - 24 * 3_600_000), at("d", 0)] },
    );
    const days = screen.getAllByRole("heading", { level: 2 }).map((day) => day.textContent);
    expect(days.slice(0, 2)).toEqual(["Dzisiaj", "Wczoraj"]);
    expect(days[2]).toContain("1970");
  });

  describe("poprawki notatki", () => {
    const editor = () => screen.getByRole("textbox", { name: "Transkrypcja" });
    const items = manyNotes(2);

    test("zapisują się same, a słownik uczy się po zakończeniu edycji", async () => {
      const saveTranscript = vi.fn(async () => undefined);
      const correctTranscript = vi.fn(async () => 0);
      await renderPage({ saveTranscript, correctTranscript }, { items });

      await userEvent.type(editor(), " Koniec");
      await waitFor(() =>
        expect(saveTranscript).toHaveBeenLastCalledWith("note-0", "Notatka numer 0. Koniec"),
      );
      expect(await screen.findByText("Zapisano")).toBeVisible();
      expect(correctTranscript).not.toHaveBeenCalled();

      await userEvent.tab();
      await waitFor(() =>
        expect(correctTranscript).toHaveBeenCalledWith(
          "note-0",
          "Notatka numer 0.",
          "Notatka numer 0. Koniec",
        ),
      );
    });

    test("nie giną przy natychmiastowej zmianie notatki ani ekranu", async () => {
      const correctTranscript = vi.fn(async () => 0);
      const { unmount } = await renderPage({ correctTranscript }, { items });

      fireEvent.change(editor(), { target: { value: "Pierwsza poprawka" } });
      fireEvent.click(screen.getByRole("button", { name: "Notatka numer 1." }));
      expect(editor()).toHaveValue("Notatka numer 1.");
      await waitFor(() =>
        expect(correctTranscript).toHaveBeenCalledWith(
          "note-0",
          "Notatka numer 0.",
          "Pierwsza poprawka",
        ),
      );
      fireEvent.click(screen.getByRole("button", { name: "Pierwsza poprawka" }));
      expect(editor()).toHaveValue("Pierwsza poprawka");

      fireEvent.change(editor(), { target: { value: "Druga poprawka" } });
      unmount();
      await waitFor(() =>
        expect(correctTranscript).toHaveBeenLastCalledWith(
          "note-0",
          "Pierwsza poprawka",
          "Druga poprawka",
        ),
      );
    });

    test("po nieudanym zapisie zostają na ekranie i można ponowić", async () => {
      let broken = true;
      const saveTranscript = vi.fn(async () => {
        if (broken) throw "[storage_failed] disk full";
      });
      const correctTranscript = vi.fn(async () => 0);
      await renderPage({ saveTranscript, correctTranscript }, { items });

      fireEvent.change(editor(), { target: { value: "Ważna poprawka" } });
      expect(
        await screen.findByText(/^Nie zapisano poprawek: Nie udało się odczytać lub zapisać/),
      ).toBeVisible();
      expect(editor()).toHaveValue("Ważna poprawka");

      broken = false;
      await userEvent.click(screen.getByRole("button", { name: "Ponów" }));
      await waitFor(() => expect(correctTranscript).toHaveBeenCalled());
      expect(screen.queryByText(/Nie zapisano poprawek/)).toBeNull();
    });

    test("wyczyszczenie pola nie kasuje notatki", async () => {
      const saveTranscript = vi.fn(async () => undefined);
      const correctTranscript = vi.fn(async () => 0);
      await renderPage({ saveTranscript, correctTranscript }, { items });

      fireEvent.change(editor(), { target: { value: " " } });
      expect(screen.getByText("Pusty tekst nie zostanie zapisany.")).toBeVisible();
      expect(screen.getByRole("button", { name: "Kopiuj" })).toBeDisabled();
      fireEvent.blur(editor());
      await waitFor(() => expect(editor()).toHaveValue("Notatka numer 0."));
      expect(saveTranscript).not.toHaveBeenCalled();
      expect(correctTranscript).not.toHaveBeenCalled();
    });

    test("kopiowanie bierze tekst z ekranu, a wklejanie czeka na zapis", async () => {
      const writeText = vi.fn(async () => undefined);
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
      const order: string[] = [];
      await renderPage(
        {
          correctTranscript: async () => {
            order.push("zapis");
            return 0;
          },
          pasteTranscript: async () => void order.push("wklejenie"),
        },
        { items },
      );

      fireEvent.change(editor(), { target: { value: "To widzę" } });
      fireEvent.click(screen.getByRole("button", { name: "Kopiuj" }));
      await waitFor(() => expect(writeText).toHaveBeenCalledWith("To widzę"));
      await waitFor(() => expect(screen.getByRole("button", { name: "Wklej" })).toBeEnabled());
      fireEvent.click(screen.getByRole("button", { name: "Wklej" }));
      await waitFor(() => expect(order).toEqual(["zapis", "wklejenie"]));
    });

    test("ponowne przetworzenie pokazuje nowy tekst zamiast starej poprawki", async () => {
      let stored = items;
      const { reload } = await renderPage({
        listHistory: async (query) => historyPage(stored, query),
        retryTranscription: async () => {
          stored = [{ ...items[0], text: "Nowy tekst modelu" }, items[1]];
          return snapshot;
        },
      });
      fireEvent.change(editor(), { target: { value: "Moja poprawka" } });
      fireEvent.click(screen.getByRole("button", { name: "Przetwórz ponownie" }));
      await waitFor(() => expect(editor()).toHaveValue("Notatka numer 0."));
      reload(1);
      await waitFor(() => expect(editor()).toHaveValue("Nowy tekst modelu"));
    });
  });
});
