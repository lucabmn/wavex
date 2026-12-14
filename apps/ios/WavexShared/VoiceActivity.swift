import ActivityKit
import AppIntents
import Foundation

struct VoiceActivityAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var orb: VoiceActivityOrb
        var muted: Bool
        var since: Date?
        /// The agent on the line; none is the voice session. Set by the app
        /// itself: the activity is local and takes no pushes.
        var callee: String? = nil
    }

    var host: String
}

enum VoiceActivityOrb: String, Codable, Hashable {
    case connecting, listening, speaking, working, awaiting, muted

    func status(callee: String?) -> String {
        switch self {
        case .connecting: "Connecting…"
        case .listening: "Listening"
        case .speaking: "Speaking"
        case .working: "Working on it…"
        case .awaiting: "\(callee ?? "Codex") needs your answer"
        case .muted: "Muted"
        }
    }
}

enum VoiceActivityAction {
    case toggleMute, end

    @MainActor static var handler: ((VoiceActivityAction) -> Void)?
}

struct ToggleVoiceMuteIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Mute or Unmute Voice"
    static var isDiscoverable: Bool { false }

    init() {}

    func perform() async throws -> some IntentResult {
        await MainActor.run { VoiceActivityAction.handler?(.toggleMute) }
        return .result()
    }
}

struct EndVoiceCallIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "End Voice Call"
    static var isDiscoverable: Bool { false }

    init() {}

    func perform() async throws -> some IntentResult {
        await MainActor.run { VoiceActivityAction.handler?(.end) }
        return .result()
    }
}
