import AudioToolbox
import UIKit

/// A named call may have used a different computer from the default.
struct VoiceRetry {
    weak var owner: AnyObject?
    let host: String
    let agent: String?

    func matches(owner: AnyObject?, host: String, takesTargets: Bool) -> Bool {
        guard let owner else { return false }
        return self.owner === owner && self.host == host && (agent == nil || takesTargets)
    }
}

@MainActor
final class RemoteVoiceController {
    static let capability = voiceHostCapability()
    static let targetCapability = voiceTargetCapability()
    /// How often a call that takes over another's line asks again while
    /// the host still holds it for the one just hung up, as the desktop does.
    private static let redialTries = 8
    static var forced: Bool {
        ProcessInfo.processInfo.arguments.contains("-remote-voice") || ProcessInfo.processInfo.environment["WAVEX_REMOTE_VOICE"] == "1"
    }

    private weak var app: AppModel?
    private var call: VoiceCall?
    private var media: NativeVoiceMedia?
    private var device: DeviceView?
    private var redials = 0
    private var redial: Task<Void, Never>?
    private var generation: UInt64 = 0
    private var observers: [UUID: () -> Void] = [:]
    private var proximity: NSObjectProtocol?
    private let liveActivity = VoiceActivityController()

    private(set) var state: VoiceCallState?
    private(set) var endReason: VoiceCallEnd?
    /// The agent this call asked for; none is whoever answers by default.
    private var retry: VoiceRetry?
    var target: String? { retry?.agent }
    private(set) var answer: VoiceAnswer?
    private(set) var muted = false
    private(set) var hostName = ""
    private(set) var activeSince: Date?
    private(set) var styles: [String] = defaultVoiceStyles()

    var live: Bool {
        #if DEBUG
        return call != nil || redial != nil || previewing
        #else
        return call != nil || redial != nil
        #endif
    }
    var active: Bool { state?.phase == .active }
    var orb: VoiceOrb { state?.orb ?? (live ? .connecting : .idle) }

    init(app: AppModel) {
        self.app = app
        liveActivity.attach(to: self)
    }

    static func compatible(_ device: DeviceView) -> Bool {
        device.isExecutionHost && device.capabilities.contains(capability)
    }

    static func takesTargets(_ device: DeviceView) -> Bool {
        device.capabilities.contains(targetCapability)
    }

    var hosts: [DeviceView] { app?.client?.devices().filter { $0.online && Self.compatible($0) } ?? [] }

    var available: Bool {
        Self.forced || (app?.client?.devices().contains(where: Self.compatible) ?? false)
    }

    private var preferenceKey: String {
        "remoteVoice.\(app?.client?.userId() ?? "none").\(app?.client?.orgId() ?? "none")"
    }
    var selectedHost: String? {
        get { UserDefaults.standard.string(forKey: preferenceKey + ".host") }
        set { if !live { UserDefaults.standard.set(newValue, forKey: preferenceKey + ".host"); changed() } }
    }
    var selectedStyle: String? {
        get { UserDefaults.standard.string(forKey: preferenceKey + ".style") }
        set { UserDefaults.standard.set(newValue, forKey: preferenceKey + ".style"); changed() }
    }

    var startHost: DeviceView? {
        let hosts = self.hosts
        if let id = selectedHost, let host = hosts.first(where: { $0.id == id }) { return host }
        return hosts.count == 1 ? hosts.first : nil
    }

    /// Who answers a call that names nobody: the chief where there is one
    /// and the voice device knows agents, else the voice session.
    var defaultCallee: AgentView? {
        guard let agents = app?.agents, let id = agents.chiefId else { return nil }
        if let host = live ? device : startHost, !Self.takesTargets(host) { return nil }
        return agents.agents.first { $0.id == id }
    }

    /// Who is, or is about to be, on the line; nobody is the voice session.
    var callee: AgentView? {
        if let answer { return answer.agentId.flatMap { app?.agent($0) } }
        if let target { return app?.agent(target) }
        return defaultCallee
    }

    var calleeName: String { callee?.name ?? "Codex" }

    /// What the voice entry says it does before any call runs.
    var entryTitle: String { "Talk to \(defaultCallee?.name ?? "Codex")" }

    /// Where a call to an agent would go, or why it can't be placed yet.
    enum AgentLine {
        case host(DeviceView)
        case choose([DeviceView])
        case blocked(String)
    }

    func line(for agent: AgentView) -> AgentLine {
        if live, let device {
            return Self.takesTargets(device) ? .host(device) : .blocked(Self.message(for: .updateHost, host: device.name))
        }
        let hosts = self.hosts
        guard !hosts.isEmpty else {
            return .blocked(available
                ? "Your voice device is offline. You can call \(agent.name) once it is back."
                : "No device can host voice yet. Start Wavex with remote voice enabled on your Mac or server.")
        }
        let ready = hosts.filter(Self.takesTargets)
        guard !ready.isEmpty else {
            return .blocked(Self.message(for: .updateHost, host: (startHost ?? hosts[0]).name))
        }
        if let chosen = startHost, Self.takesTargets(chosen) { return .host(chosen) }
        return ready.count == 1 ? .host(ready[0]) : .choose(ready)
    }

    func observe(_ callback: @escaping () -> Void) -> AnyObject {
        let id = UUID()
        observers[id] = callback
        return Token { [weak self] in self?.observers[id] = nil }
    }
    private func changed() { for callback in observers.values { callback() } }

    /// Places a call, to `agent` or to whoever answers by default. There is
    /// one call at a time: asking for someone else while one runs hangs up
    /// and dials again, and asking for who is already on the line keeps it.
    @discardableResult
    func start(host: DeviceView? = nil, agent: String? = nil) -> Bool {
        let switching = live
        if switching, agent == nil || agent == target || agent == answer?.agentId { return true }
        guard let client = app?.client, let device = host ?? (switching ? self.device : nil) ?? startHost else { return false }
        if switching { release() }
        if host != nil, agent == nil { selectedHost = device.id }
        retry = VoiceRetry(owner: client, host: device.id, agent: agent)
        redials = switching ? Self.redialTries : 0
        dial(client, device)
        UIApplication.shared.isIdleTimerDisabled = true
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        if !switching { CallSound.start.play() }
        changed()
        return true
    }

    /// Calls whoever the last call was for again.
    @discardableResult
    func startAgain() -> Bool {
        guard !live else { return true }
        guard let retry, let host = hosts.first(where: {
            retry.matches(owner: app?.client, host: $0.id, takesTargets: Self.takesTargets($0))
        }) else { return false }
        return start(host: host, agent: retry.agent)
    }

    private func dial(_ client: CoreClient, _ device: DeviceView) {
        generation &+= 1
        state = nil; endReason = nil; answer = nil; muted = false; activeSince = nil
        self.device = device
        hostName = device.name
        let media = NativeVoiceMedia()
        self.media = media
        let generation = self.generation
        media.onFailure = { [weak self] in
            guard let self, self.generation == generation else { return }
            self.finish(reason: .audioUnavailable)
        }
        let listener = VoiceListenerBridge(controller: self, generation: generation)
        let call = client.startVoiceCall(
            hostDeviceId: device.id,
            target: target.map { VoiceCallTarget.agent(agentId: $0) },
            voice: selectedStyle,
            media: media,
            listener: listener
        )
        self.call = call
        media.call = call
    }

    /// Lets go of the line without ending what the person sees as the call.
    private func release() {
        #if DEBUG
        previewing = false
        previewTimer?.invalidate()
        #endif
        generation &+= 1
        redial?.cancel()
        redial = nil
        media?.close()
        call?.stop()
        call = nil; media = nil; state = nil; answer = nil; activeSince = nil
        setProximityMonitoring(false)
    }

    func toggleMute() {
        guard live else { return }
        muted.toggle()
        media?.muteLocally(muted)
        call?.setMuted(muted: muted)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        changed()
    }

    func stop() {
        guard live else { return }
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        finish(reason: nil)
    }

    func signOut() {
        stop()
        retry = nil
        hostName = ""
        endReason = nil
        muted = false
        styles = defaultVoiceStyles()
        changed()
    }

    func dismissEndReason() {
        guard endReason != nil else { return }
        endReason = nil
        changed()
    }

    private func finish(reason: VoiceCallEnd?) {
        let sounds = (call != nil || redial != nil) && (activeSince != nil || reason == nil)
        release()
        if sounds { CallSound.end.play() }
        redials = 0
        device = nil
        endReason = reason
        UIApplication.shared.isIdleTimerDisabled = false
        if let reason {
            UINotificationFeedbackGenerator().notificationOccurred(.error)
            if let window = Self.keyWindow, !(Self.top(window.rootViewController) is VoiceStageViewController) {
                endReason = nil
                Toast.show(message(for: reason), action: Self.remedy(for: reason), in: window) { [weak self] in
                    if reason == .microphoneDenied, let url = URL(string: UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    } else if let self, let app = self.app, self.startAgain() {
                        Self.top(window.rootViewController)?.presentVoiceStage(app: app, source: nil)
                    }
                }
            }
        }
        changed()
    }

    /// What the person can do about a call that ended, if calling again or
    /// a trip to Settings could help. Nothing here helps a device that has
    /// to be updated first.
    static func remedy(for reason: VoiceCallEnd) -> String? {
        switch reason {
        case .microphoneDenied: return "Settings"
        case .updateHost, .hostIncompatible, .runtimeMissing: return nil
        default: return "Retry"
        }
    }

    private static var keyWindow: UIWindow? {
        UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
    }

    private static func top(_ controller: UIViewController?) -> UIViewController? {
        var top = controller
        while let presented = top?.presentedViewController { top = presented }
        return top
    }

    fileprivate func receive(_ state: VoiceCallState, generation: UInt64) {
        guard generation == self.generation, live else { return }
        let becameActive = state.phase == .active && self.state?.phase != .active
        self.state = state
        if !state.voices.isEmpty { styles = state.voices }
        if becameActive {
            activeSince = Date()
            setProximityMonitoring(true)
            UINotificationFeedbackGenerator().notificationOccurred(.success)
        }
        changed()
    }

    fileprivate func answered(_ answer: VoiceAnswer, generation: UInt64) {
        guard generation == self.generation, live else { return }
        self.answer = answer
        changed()
    }

    fileprivate func closed(_ reason: VoiceCallEnd?, generation: UInt64) {
        guard generation == self.generation, live else { return }
        // The host has one line, and the call this one replaced may not have
        // let go of it yet.
        if reason == .busy, redials > 0, let client = app?.client, let device {
            redials -= 1
            release()
            let generation = self.generation
            redial = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: 400_000_000)
                guard let self, !Task.isCancelled, self.generation == generation else { return }
                self.redial = nil
                self.dial(client, device)
                self.changed()
            }
            changed()
            return
        }
        finish(reason: reason)
    }

    private func setProximityMonitoring(_ on: Bool) {
        UIDevice.current.isProximityMonitoringEnabled = on
        if on, proximity == nil {
            proximity = NotificationCenter.default.addObserver(forName: UIDevice.proximityStateDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.media?.setNearEar(UIDevice.current.proximityState) }
            }
        } else if !on, let proximity {
            NotificationCenter.default.removeObserver(proximity)
            self.proximity = nil
        }
    }

    var elapsedText: String? {
        guard let activeSince else { return nil }
        let seconds = max(0, Int(Date().timeIntervalSince(activeSince)))
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    var statusText: String {
        guard let state else {
            guard live else { return "Codex voice" }
            return "Calling \(callee?.name ?? hostName)…"
        }
        if state.phase == .connecting { return "Connecting to \(hostName)…" }
        if state.phase == .ending { return "Ending…" }
        switch state.orb {
        case .speaking: return "Speaking"
        case .awaitingInput: return "\(calleeName) needs your answer"
        case .working: return "Working on it…"
        case .muted: return "Muted"
        default: return "Listening"
        }
    }

    func message(for reason: VoiceCallEnd) -> String {
        Self.message(for: reason, host: hostName.isEmpty ? "the selected device" : hostName, callee: callee?.name)
    }

    static func message(for reason: VoiceCallEnd, host: String, callee: String? = nil) -> String {
        switch reason {
        case .microphoneDenied: return "Wavex needs microphone access to talk with \(callee ?? "Codex")."
        case .audioUnavailable: return "The audio connection closed. Start a new call to reconnect."
        case .runtimeMissing: return "Voice needs the audio helper of Codex's own installer on \(host). Install or update Codex there, then try again."
        case .signInRequired: return "Sign in to Codex with ChatGPT on \(host)."
        case .usageUnavailable: return "Codex usage is currently unavailable on \(host)."
        case .busy: return "\(host) is already on a voice call."
        case .hostUnavailable: return "\(host) isn't reachable right now."
        case .hostIncompatible: return "Update Wavex on \(host) and enable remote voice there."
        case .connectionLost: return "The call dropped. Start a new one to reconnect."
        case .updateHost: return "Calling an agent needs a newer Wavex on \(host). \(voiceUpdateHostHint())."
        case .calleeUnavailable: return "\(callee ?? "That agent") can't be called right now."
        case .other: return "The call ended unexpectedly. Start a new one to try again."
        }
    }

    #if DEBUG
    private var previewing = false
    private var previewTimer: Timer?

    func preview() {
        previewing = true
        hostName = "Fedora"
        activeSince = Date().addingTimeInterval(-83)
        let script: [(VoiceOrb, VoiceCallWork, String, VoiceSpeaker?)] = [
            (.listening, .idle, "Open a chat on the Mac and ask Claude to fix the failing sync test", .user),
            (.speaking, .idle, "On it. I'm starting a Claude session in the comet project to look at the sync test.", nil),
            (.working, .working, "On it. I'm starting a Claude session in the comet project to look at the sync test.", .assistant),
            (.awaitingInput, .awaitingInput, "Claude wants to know whether to update the fixture or the parser.", .assistant),
        ]
        var step = 0
        previewTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let turn = (step / 40) % script.count
                let (orb, work, caption, speaker) = script[turn]
                let wave = Float(abs(sin(Double(step) / 2.3)))
                let words = caption.split(separator: " ")
                let streamed = words.prefix(1 + (step % 40) / 3).joined(separator: " ")
                self.state = VoiceCallState(phase: .active, orb: orb, chatId: "voice-orchestrator-preview", work: work, muted: self.muted, speaking: orb == .speaking, caption: streamed, captionSpeaker: speaker, captionItem: "preview-\(turn)", microphone: orb == .listening ? wave : 0, speaker: orb == .speaking ? wave : 0, voices: [])
                step += 1
                self.changed()
            }
        }
    }
    #endif

    private final class Token {
        let cancel: () -> Void
        init(cancel: @escaping () -> Void) { self.cancel = cancel }
        deinit { cancel() }
    }
}

@MainActor
private enum CallSound: String {
    case start = "voice-start"
    case end = "voice-end"

    private static var loaded: [CallSound: SystemSoundID] = [:]

    func play() {
        if Self.loaded[self] == nil, let url = Bundle.main.url(forResource: rawValue, withExtension: "wav") {
            var id: SystemSoundID = 0
            if AudioServicesCreateSystemSoundID(url as CFURL, &id) == kAudioServicesNoError { Self.loaded[self] = id }
        }
        if let id = Self.loaded[self] { AudioServicesPlaySystemSound(id) }
    }
}

private final class VoiceListenerBridge: VoiceCallListener, @unchecked Sendable {
    private weak var controller: RemoteVoiceController?
    private let generation: UInt64
    init(controller: RemoteVoiceController, generation: UInt64) { self.controller = controller; self.generation = generation }
    func onVoiceState(state: VoiceCallState) {
        let controller = controller; let generation = generation
        Task { @MainActor [weak controller] in controller?.receive(state, generation: generation) }
    }
    func onVoiceAnswered(answer: VoiceAnswer) {
        let controller = controller; let generation = generation
        Task { @MainActor [weak controller] in controller?.answered(answer, generation: generation) }
    }
    func onVoiceClosed(reason: VoiceCallEnd?) {
        let controller = controller; let generation = generation
        Task { @MainActor [weak controller] in controller?.closed(reason, generation: generation) }
    }
}
