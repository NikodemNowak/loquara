import SwiftUI

struct HomeView: View {
    @Environment(DictationController.self) private var controller
    @State private var download = ModelDownload()
    @State private var copied = false

    private var ready: Bool {
        #if targetEnvironment(simulator)
        if ProcessInfo.processInfo.arguments.contains("-demo") { return true }
        #endif
        return controller.settings.model.isDownloaded || download.finished
    }

    var body: some View {
        NavigationStack {
            Group {
                if ready { dictation } else { setup }
            }
            .padding(.horizontal, 20)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color("Background").ignoresSafeArea())
            .navigationTitle("Loquara")
            .toolbar {
                if ready {
                    ToolbarItem(placement: .topBarLeading) {
                        NavigationLink { HistoryView() } label: { Image(systemName: "clock") }
                            .accessibilityLabel("Historia")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink { SettingsView() } label: { Image(systemName: "gearshape") }
                        .accessibilityLabel("Ustawienia")
                }
            }
        }
    }

    private var setup: some View {
        VStack(alignment: .leading, spacing: 16) {
            Spacer()
            Text("Pobierz model mowy").font(.largeTitle.bold())
            Text("Raz, około 0,5 GB. Potem Loquara działa bez internetu, a nagrania nie opuszczają telefonu.")
                .foregroundStyle(.secondary)
            Spacer()
            DownloadControl(model: controller.settings.model, download: download)
        }
        .padding(.bottom, 24)
    }

    private var dictation: some View {
        VStack(spacing: 20) {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let problem = controller.problem {
                        Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                    }
                    if controller.lastText.isEmpty {
                        Text("Ustaw skrót „Dyktuj” pod przyciskiem czynności. Naciśnij, mów i przełączaj się między aplikacjami. Naciśnij drugi raz, a tekst trafi do schowka.")
                            .foregroundStyle(.secondary)
                    } else {
                        Text(controller.lastText).font(.title3).textSelection(.enabled)
                        Button(copied ? "Skopiowane" : "Kopiuj", systemImage: copied ? "checkmark" : "doc.on.doc") {
                            UIPasteboard.general.string = controller.lastText
                            copied = true
                            Task { try? await Task.sleep(for: .seconds(1.5)); copied = false }
                        }
                        .buttonStyle(.bordered)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 8)
            }
            status
            RecordButton()
        }
        .padding(.bottom, 28)
    }

    @ViewBuilder private var status: some View {
        switch controller.phase {
        case .idle: Text("Dotknij, żeby dyktować").foregroundStyle(.secondary)
        case .recording(let since):
            HStack(spacing: 16) {
                Text(since, style: .timer).monospacedDigit().font(.title2)
                Button("Odrzuć") { Task { await controller.cancel() } }
            }
        case .transcribing: Text("Przepisuję…").foregroundStyle(.secondary)
        }
    }
}

private struct RecordButton: View {
    @Environment(DictationController.self) private var controller
    @Environment(\.colorScheme) private var scheme

    private var isRecording: Bool { if case .recording = controller.phase { true } else { false } }

    var body: some View {
        Button {
            Task {
                do { _ = try await controller.toggle() } catch { controller.problem = error.localizedDescription }
            }
        } label: {
            ZStack {
                if isRecording {
                    TimelineView(.periodic(from: .now, by: 0.08)) { _ in
                        Circle().fill(Color("Lilac").opacity(0.45))
                            .scaleEffect(1.08 + CGFloat(controller.level) * 0.42)
                            .animation(.easeOut(duration: 0.12), value: controller.level)
                    }
                }
                Circle().fill(Color.primary)
                if controller.phase == .transcribing {
                    ProgressView().tint(Color(uiColor: .systemBackground))
                } else {
                    Image(systemName: isRecording ? "stop.fill" : "mic.fill")
                        .font(.system(size: 34)).foregroundStyle(Color(uiColor: .systemBackground))
                }
            }
            .frame(width: 96, height: 96)
        }
        .buttonStyle(.plain)
        .disabled(controller.phase == .transcribing)
        .sensoryFeedback(.impact, trigger: isRecording)
        .accessibilityLabel(isRecording ? "Zakończ dyktowanie" : "Dyktuj")
        .frame(height: 140)
    }
}

@MainActor @Observable
final class ModelDownload {
    enum State: Equatable { case idle, downloading(Double), preparing, failed(String) }
    private(set) var state: State = .idle
    private(set) var finished = false

    func run(_ model: SpeechModel) async {
        state = .downloading(0)
        UIApplication.shared.isIdleTimerDisabled = true
        defer { UIApplication.shared.isIdleTimerDisabled = false }
        do {
            try await SpeechEngine.shared.download(model) { fraction in
                Task { @MainActor in
                    if case .downloading(let shown) = self.state, fraction > shown { self.state = .downloading(fraction) }
                }
            }
            // The first load compiles the model for this phone's chip; later ones are quick.
            state = .preparing
            try await SpeechEngine.shared.prepare(model)
            state = .idle
            finished = true
        } catch {
            state = .failed(error.localizedDescription)
        }
    }
}

struct DownloadControl: View {
    let model: SpeechModel
    let download: ModelDownload

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            switch download.state {
            case .downloading(let fraction):
                ProgressView(value: fraction)
                Text("Pobieram: \(Int(fraction * 100))%. Zostaw aplikację otwartą.").foregroundStyle(.secondary)
            case .preparing:
                ProgressView()
                Text("Przygotowuję model dla tego telefonu. To może potrwać parę minut.").foregroundStyle(.secondary)
            case .idle, .failed:
                if case .failed(let reason) = download.state {
                    Text("Nie udało się: \(reason)").foregroundStyle(.orange)
                }
                Button { Task { await download.run(model) } } label: {
                    Text("Pobierz \(model.name)").font(.headline).frame(maxWidth: .infinity, minHeight: 34)
                        .foregroundStyle(Color(uiColor: .systemBackground))
                }
                .buttonStyle(.borderedProminent).tint(.primary)
            }
        }
    }
}
