import SwiftUI

@main
struct LoquaraApp: App {
    @State private var controller = DictationController.shared
    @Environment(\.scenePhase) private var scenePhase

    init() {
        #if targetEnvironment(simulator)
        let arguments = ProcessInfo.processInfo.arguments
        if arguments.contains("-demo") {
            // An activity can only be requested once the app is active.
            Task {
                try? await Task.sleep(for: .seconds(1))
                DictationController.shared.showDemo(recording: arguments.contains("-recording"))
            }
        }
        #endif
    }

    var body: some Scene {
        WindowGroup {
            HomeView()
                .environment(controller)
                .onChange(of: scenePhase, initial: true) { _, phase in
                    if phase == .active { Task { await controller.recoverRecordings() } }
                }
        }
    }
}
