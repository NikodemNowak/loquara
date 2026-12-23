import SwiftUI

struct SettingsView: View {
    @Environment(DictationController.self) private var controller
    @State private var downloads = [SpeechModel: ModelDownload]()

    var body: some View {
        @Bindable var settings = controller.settings
        Form {
            Section("Język") {
                Picker("Język", selection: $settings.language) {
                    ForEach(DictationLanguage.allCases) { Text($0.name).tag($0) }
                }
                .pickerStyle(.segmented).labelsHidden()
            }
            Section {
                ForEach(SpeechModel.allCases) { model in
                    ModelRow(model: model, download: downloads[model] ?? ModelDownload(), selection: $settings.model)
                }
            } header: {
                Text("Model")
            }
            Section {
                Toggle("Usuwaj „yyy” i powtórzenia", isOn: $settings.clean)
                    .disabled(settings.model != .cohereNano)
            }
            Section {
                ForEach($settings.replacements) { $rule in
                    HStack {
                        TextField("klod kod", text: $rule.heard)
                        Image(systemName: "arrow.right").foregroundStyle(.secondary)
                        TextField("Claude Code", text: $rule.written)
                    }
                    .autocorrectionDisabled().textInputAutocapitalization(.never)
                }
                .onDelete { settings.replacements.remove(atOffsets: $0) }
                Button("Dodaj słowo", systemImage: "plus") { settings.replacements.append(Replacement()) }
            } header: {
                Text("Słownik")
            } footer: {
                Text("Po lewej to, co model zapisuje źle, po prawej to, co ma być w tekście.")
            }
            Section {
                Text("Ustawienia → Przycisk czynności → Skrót → Loquara → Dyktuj.")
                Text("Bez przycisku czynności: Dostępność → Dotyk → Stuknięcie w tył.")
            } header: {
                Text("Start bez otwierania aplikacji")
            }
            Section {
                Text("Ustawienia → Ogólne → Klawiatura → Klawiatury → Dodaj → Loquara, potem włącz Pełny dostęp.")
            } header: {
                Text("Klawiatura")
            } footer: {
                Text("Opcjonalna. Wstawia ostatnie dyktowanie przy kursorze jednym dotknięciem.")
            }
        }
        .navigationTitle("Ustawienia")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            for model in SpeechModel.allCases where downloads[model] == nil { downloads[model] = ModelDownload() }
        }
    }
}

private struct ModelRow: View {
    let model: SpeechModel
    let download: ModelDownload
    @Binding var selection: SpeechModel
    @State private var isDownloaded: Bool

    init(model: SpeechModel, download: ModelDownload, selection: Binding<SpeechModel>) {
        self.model = model
        self.download = download
        _selection = selection
        _isDownloaded = State(initialValue: model.isDownloaded)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Button { if isDownloaded { selection = model } } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.name).foregroundStyle(.primary)
                        Text(model.note).font(.footnote).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if selection == model { Image(systemName: "checkmark").fontWeight(.semibold) }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if !isDownloaded { DownloadControl(model: model, download: download) }
        }
        .onChange(of: download.finished) { isDownloaded = model.isDownloaded }
        .swipeActions {
            if isDownloaded, selection != model {
                Button("Usuń", role: .destructive) {
                    Task { await SpeechEngine.shared.delete(model); isDownloaded = false }
                }
            }
        }
    }
}

struct HistoryView: View {
    @Environment(DictationController.self) private var controller
    @State private var copiedID: UUID?
    @State private var confirmClear = false

    var body: some View {
        List {
            ForEach(controller.history.entries) { entry in
                Button {
                    UIPasteboard.general.string = entry.text
                    copiedID = entry.id
                } label: {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(entry.text).lineLimit(5).foregroundStyle(.primary)
                        Text(copiedID == entry.id ? "Skopiowane" : entry.date.formatted(date: .abbreviated, time: .shortened))
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                .swipeActions { Button("Usuń", role: .destructive) { controller.history.remove(entry) } }
            }
        }
        .overlay {
            if controller.history.entries.isEmpty {
                ContentUnavailableView("Brak dyktowań", systemImage: "clock", description: Text("Każde dyktowanie zapisze się tutaj."))
            }
        }
        .navigationTitle("Historia")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !controller.history.entries.isEmpty { Button("Wyczyść") { confirmClear = true } }
        }
        .confirmationDialog("Usunąć całą historię?", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("Usuń wszystko", role: .destructive) { controller.history.clear() }
        }
    }
}
