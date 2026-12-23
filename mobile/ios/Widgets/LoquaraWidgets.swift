import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

@main
struct LoquaraWidgets: WidgetBundle {
    var body: some Widget { DictationLiveActivity() }
}

private let lilac = Color(red: 0.776, green: 0.753, blue: 0.859)

struct DictationLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: DictationActivityAttributes.self) { context in
            HStack(spacing: 14) {
                StageIcon(stage: context.state.stage).font(.title2)
                StatusText(state: context.state)
                Spacer(minLength: 0)
                if context.state.stage == .recording { Controls() }
            }
            .padding(16)
            .foregroundStyle(.white)
            .activityBackgroundTint(.black)
            .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    StageIcon(stage: context.state.stage).font(.title2).padding(.leading, 6)
                }
                DynamicIslandExpandedRegion(.center) { StatusText(state: context.state) }
                DynamicIslandExpandedRegion(.bottom) {
                    if context.state.stage == .recording { Controls().padding(.top, 4) }
                }
            } compactLeading: {
                StageIcon(stage: context.state.stage)
            } compactTrailing: {
                if context.state.stage == .recording {
                    Text(context.state.startedAt, style: .timer)
                        .monospacedDigit().frame(maxWidth: 44).foregroundStyle(lilac)
                }
            } minimal: {
                StageIcon(stage: context.state.stage)
            }
            .keylineTint(lilac)
        }
    }
}

private struct StageIcon: View {
    let stage: DictationActivityAttributes.Stage
    var body: some View {
        switch stage {
        case .recording: Image(systemName: "waveform").foregroundStyle(lilac)
        case .transcribing: Image(systemName: "ellipsis").foregroundStyle(lilac)
        case .copied: Image(systemName: "checkmark").foregroundStyle(.green)
        case .failed: Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
        }
    }
}

private struct StatusText: View {
    let state: DictationActivityAttributes.ContentState
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            switch state.stage {
            case .recording:
                Text("Nagrywam").font(.headline)
                Text(state.startedAt, style: .timer).monospacedDigit().font(.subheadline).opacity(0.7)
            case .transcribing:
                Text("Przepisuję").font(.headline)
            case .copied:
                Text("Skopiowane").font(.headline)
                Text(state.message).font(.subheadline).lineLimit(2).opacity(0.7)
            case .failed:
                Text(state.message).font(.subheadline).lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct Controls: View {
    var body: some View {
        HStack(spacing: 10) {
            Button(intent: CancelDictationIntent()) {
                Image(systemName: "xmark").frame(minWidth: 28, minHeight: 28)
            }
            .tint(.gray).accessibilityLabel("Odrzuć nagranie")
            Button(intent: FinishDictationIntent()) {
                Label("Zakończ", systemImage: "stop.fill").font(.headline).frame(minHeight: 28)
            }
            .tint(lilac)
        }
        .buttonStyle(.bordered)
    }
}
