import Foundation

/// What the agent editor holds while the person changes it, and the words
/// and rules the pages that change agents share. Nothing here talks to the
/// core: the pages hand it what they read and save what it makes.
struct AgentForm: Equatable {
    var name = ""
    var role = ""
    var emoji = ""
    var groupId: String?
    var instructions = ""
    /// Where a new agent lives; `nil` lets the person's computers pick.
    var homeDeviceId: String?
    var place: AgentPlace = .host
    /// What its new chats start with; no harness is its computer's default.
    var harness: String?
    var model: String?
    var reasoning: String?
    var access: String?
    var voice: String?
    var chief = false
    /// The connected apps it may use, by id.
    var apps: [String] = []
    /// Every enabled MCP server, or only `servers`.
    var allServers = true
    var servers: [String] = []
    var hue: String?
    /// What the agent had where the form shows nothing for it: kept as it was.
    var had: ChatConfig?
    var hadApps: [String]?
    var hadServers: [String]?

    init() {}

    init(agent: AgentView) {
        name = agent.name
        role = agent.role ?? ""
        emoji = agent.emoji ?? ""
        groupId = agent.groupId
        instructions = agent.instructions
        homeDeviceId = agent.homeDeviceId
        place = agent.place
        harness = agent.config?.harness
        model = agent.config?.model
        reasoning = agent.config?.reasoning
        access = agent.config?.access
        voice = agent.voice
        chief = agent.chiefMarked
        apps = agent.allowedIntegrations ?? []
        allServers = agent.allowedServers == nil
        servers = agent.allowedServers ?? []
        hue = agent.hue
        had = agent.config
        hadApps = agent.allowedIntegrations
        hadServers = agent.allowedServers
    }

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    func canSaveCloud(_ offer: CloudAgentOffer?) -> Bool {
        guard place == .cloud, let offer, offer.home == homeDeviceId, !offer.models.isEmpty else { return false }
        return harness == nil && model == nil || offer.models.contains {
            $0.harness == harness && (model == nil || $0.id == model)
        }
    }

    /// The config a save writes: what the agent had, with the harness, the
    /// model, the reasoning and the access as set here. None while no
    /// harness is chosen: a config names its harness.
    var config: ChatConfig? {
        guard let harness else { return nil }
        let sameHarness = had?.harness == harness
        var config = sameHarness ? had! : ChatConfig(harness: harness, model: nil, reasoning: nil, modelOptions: [:], sandbox: .workspaceWrite, access: nil)
        // A model's own options go with that model.
        if !(sameHarness && had?.model == model) { config.modelOptions = [:] }
        config.model = model
        config.reasoning = reasoning
        config.access = access
        return config
    }

    /// The agent as `saveAgent` takes it. `apps` and `servers` are the ids
    /// the page could list, or `nil` where it couldn't: then what the agent
    /// had stays, and one it has that isn't listed stays as well.
    func draft(making: Bool, appsListed: [String]?, serversListed: [String]?) -> AgentDraft {
        let emoji = emoji.trimmingCharacters(in: .whitespacesAndNewlines)
        let role = role.trimmingCharacters(in: .whitespacesAndNewlines)
        var allowedApps = hadApps
        if let listed = appsListed {
            let kept = (hadApps ?? []).filter { !listed.contains($0) }
            let chosen = listed.filter { apps.contains($0) } + kept
            allowedApps = chosen.isEmpty ? nil : chosen
        }
        var allowedServers: [String]?
        if allServers {
            allowedServers = nil
        } else if let listed = serversListed {
            let kept = (hadServers ?? []).filter { !listed.contains($0) }
            allowedServers = listed.filter { servers.contains($0) } + kept
        } else {
            allowedServers = hadServers ?? servers
        }
        return AgentDraft(
            name: trimmedName,
            role: role.isEmpty ? nil : role,
            instructions: instructions,
            config: config,
            homeDeviceId: making || place == .cloud ? homeDeviceId : nil,
            place: place,
            groupId: groupId,
            voice: voice,
            emoji: emoji.isEmpty ? nil : String(emoji.prefix(1)),
            hue: hue,
            chief: chief,
            allowedIntegrations: place == .cloud ? nil : allowedApps,
            allowedServers: allowedServers
        )
    }
}

/// One write of a task's lane and its place there.
struct LaneWrite: Equatable {
    let chatId: String
    let lane: TaskLane?
    let rank: String
}

enum AgentEdits {
    /// What a registry row can carry; the engine and the edge hold the same
    /// figure (`MAX_AGENT_INSTRUCTIONS_UNITS`) and measure as `units` does.
    static let maxInstructions = 12_000

    /// How long instructions are as the engine counts them: as JSON text
    /// without its quotes. An escaped character counts two, another control
    /// character six, one past the first plane two, any other one.
    static func units(_ text: String) -> Int {
        text.unicodeScalars.reduce(0) { n, scalar in
            switch scalar.value {
            case 0x22, 0x5C, 0x08, 0x0C, 0x0A, 0x0D, 0x09: n + 2
            case ..<0x20: n + 6
            case 0x10000...: n + 2
            default: n + 1
            }
        }
    }

    static func counter(_ text: String) -> String {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        let used = f.string(from: NSNumber(value: units(text))) ?? "\(units(text))"
        let most = f.string(from: NSNumber(value: maxInstructions)) ?? "\(maxInstructions)"
        return "\(used) / \(most)"
    }

    // MARK: Places in a lane

    private static func digit(_ s: [UInt8], _ i: Int) -> Int? {
        i < s.count ? min(max(Int(s[i]) - 97, 0), 25) : nil
    }

    /// A text that sorts after `low` and before `high`, as the desktop's
    /// board makes them; none of either is the start or the end.
    static func rankBetween(_ low: String?, _ high: String?) -> String {
        let a = Array((low ?? "").utf8)
        var b: [UInt8]? = high.map { Array($0.utf8) }
        var out: [UInt8] = []
        var i = 0
        while true {
            let x = digit(a, i) ?? 0
            let y = b.map { digit($0, i) ?? 26 } ?? 26
            if y - x > 1 {
                out.append(UInt8(97 + x + (y - x) / 2))
                return String(decoding: out, as: UTF8.self)
            }
            out.append(UInt8(97 + x))
            // Past the letter where they part, only `low` bounds what follows.
            if y != x { b = nil }
            i += 1
        }
    }

    /// `count` places in order, all after `low`.
    static func ranks(after low: String?, count: Int) -> [String] {
        var out: [String] = []
        var last = low
        for _ in 0..<max(count, 0) {
            let next = rankBetween(last, nil)
            out.append(next)
            last = next
        }
        return out
    }

    private static func rank(_ task: AgentTask) -> String? {
        task.rank.flatMap { $0.isEmpty ? nil : $0 }
    }

    /// A lane's tasks in the board's order: the ones placed by hand as
    /// placed, then the rest, the latest word first.
    static func boardOrder(_ tasks: [AgentTask]) -> [AgentTask] {
        let placed = tasks.filter { rank($0) != nil }.sorted {
            let a = rank($0)!, b = rank($1)!
            return a != b ? a < b : $0.chatId < $1.chatId
        }
        let rest = tasks.filter { rank($0) == nil }.sorted {
            $0.lastActivityMs != $1.lastActivityMs ? $0.lastActivityMs > $1.lastActivityMs : $0.chatId < $1.chatId
        }
        return placed + rest
    }

    static func boardLane(_ tasks: [AgentTask], lane: TaskLane) -> [AgentTask] {
        boardOrder(tasks.filter { $0.lane == lane })
    }

    /// The writes that put `chatId` at the end of `lane`, whose tasks (on
    /// every agent's board) are `inLane`. Tasks nobody placed come after the
    /// placed ones, so those are given the places they already show in
    /// first, each keeping the lane it had; then the task takes the next.
    static func moveToEnd(_ chatId: String, lane: TaskLane, inLane: [AgentTask]) -> [LaneWrite] {
        let others = boardOrder(inLane.filter { $0.chatId != chatId })
        let last = others.compactMap(rank).last
        let unplaced = others.filter { rank($0) == nil }
        let keys = ranks(after: last, count: unplaced.count + 1)
        var writes = zip(unplaced, keys).map { LaneWrite(chatId: $0.chatId, lane: $0.pickedLane, rank: $1) }
        writes.append(LaneWrite(chatId: chatId, lane: lane, rank: keys[keys.count - 1]))
        return writes
    }

    // MARK: Words

    static let placeLabels: [(AgentPlace, String)] = [(.host, "On the computer"), (.sandbox, "In its own sandbox"), (.cloud, "In the cloud")]

    static func placeLabel(_ place: AgentPlace) -> String {
        placeLabels.first { $0.0 == place }?.1 ?? "On the computer"
    }

    static let cloudCreate = "Creating this agent starts an isolated Cloud machine for its main chat and tasks. No repository is needed. It uses Cloud credits while awake."
    static let cloudNote = "Connected apps are unavailable. Routines do not wake the machine. Files can expire while it sleeps."
    static let cloudArchive = "Archiving keeps the Cloud machine and puts it to sleep. Files can expire while it sleeps."
    static let cloudDelete = "Deleting this agent removes its Cloud machine and permanently deletes its files. The machine stops using credits when deletion completes."

    static func canApproveDeletion(_ place: AgentPlace?) -> Bool {
        place == .cloud || place == .sandbox || place == .host
    }

    static func cloudWarning(_ command: CloudCommand) -> String? {
        switch command {
        case .setUp: "Wavex checks for an existing machine first. If none exists, it starts an isolated machine that uses Cloud credits while awake. One credit buys one minute on a small machine. Larger machines cost more."
        case .startFresh: "Starting fresh permanently deletes the old machine's files. They cannot be recovered. The new machine uses Cloud credits while awake."
        default: nil
        }
    }
    static let whereFixed = "Where an agent runs is set when it's made."
    static let deviceDefault = "Device default"
    static let letWavexPick = "Let Wavex pick"

    /// What its new chats may do without asking, in the wire form the core
    /// takes, with the desktop's names for each.
    static let accessModes: [(String, String, String)] = [
        ("supervised", "Supervised", "Ask before commands and file changes."),
        ("auto-accept-edits", "Auto-accept edits", "Apply edits, ask before other actions."),
        ("auto", "Auto", "The agent's reviewer approves safe actions; risky ones ask."),
        ("full-access", "Full access", "Run commands and edits without asking."),
    ]

    /// The levels `harness` honours, as its computer says; every level
    /// when it doesn't say (a Wavex from before), or no harness is known.
    static func offeredAccess(for harness: HarnessInfo?) -> [(String, String, String)] {
        guard let known = harness?.accessModes, !known.isEmpty else { return accessModes }
        return accessModes.filter { known.contains($0.0) }
    }

    static func accessLabel(_ access: String?) -> String {
        guard let access else { return deviceDefault }
        return accessModes.first { $0.0 == access }?.1 ?? access
    }

    static let hues = ["red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose"]

    static func titled(_ s: String) -> String {
        s.prefix(1).uppercased() + s.dropFirst()
    }

    /// The computer the agent's sandbox lives on, or its home, by name.
    private static func keeper(_ agent: AgentView) -> String {
        agent.sandbox?.keeperDeviceName ?? agent.homeDeviceName ?? "its computer"
    }

    static func archiveTitle(_ agent: AgentView) -> String { "Archive \(agent.name)?" }

    // MARK: A new main chat

    static let boardTitle = "Board"
    static let continueMenu = "Archive main chat and continue"
    static let continueAction = "Archive and continue"

    static func continueTitle(_ agent: AgentView) -> String { "Start a new main chat with \(agent.name)?" }

    static func continueBody(_ agent: AgentView) -> String {
        "The current main chat is archived and stays readable. A new one starts with a handover note that points to it. The memory in \(agent.name)'s folder stays as it is."
    }

    /// Why no new main chat was started: the home device's refusal word for
    /// word (a turn still running, messages waiting, a question open), else
    /// as any other problem.
    @MainActor static func continueProblem(_ error: Error) -> String {
        if case let AgentsError.Refused(message) = error { return message }
        return problem(error)
    }

    static func archiveBody(_ agent: AgentView) -> String {
        if agent.place == .cloud { return cloudArchive }
        guard agent.sandbox != nil else {
            return "Its chats and its folder stay, and you can bring it back from the agents page."
        }
        return titled("\(keeper(agent)) stops its sandbox and keeps the sandbox's disk. After you bring the agent back, start the sandbox again from its page.")
    }

    static func deleteTitle(_ agent: AgentView) -> String { "Delete \(agent.name)?" }

    static func deleteBody(_ agent: AgentView) -> String {
        if agent.place == .cloud { return cloudDelete }
        if agent.place == .unknown { return AgentLabels.deleteRequestNote }
        guard agent.sandbox != nil else {
            return "Its chats stay as ordinary chats, and its folder stays on its computer."
        }
        let device = keeper(agent)
        return titled("\(device) deletes its sandbox and the sandbox's disk. Its chats stay as ordinary chats, and its folder stays on \(device).")
    }

    static func groupMembers(_ count: Int) -> String {
        switch count {
        case 0: "No agents"
        case 1: "1 agent"
        default: "\(count) agents"
        }
    }

    static func deleteGroupBody(_ name: String, members: Int) -> String {
        let rest = switch members {
        case 0: "It has no agents."
        case 1: "Its agent stays, in no group."
        default: "Its \(members) agents stay, in no group."
        }
        return "Delete \(name)? \(rest)"
    }

    /// A sentence the core said, ended as one.
    static func sentence(_ s: String) -> String {
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let last = t.last else { return t }
        return ".!?…".contains(last) ? t : t + "."
    }

    /// Why a change to the agents wasn't made, in words for the person.
    @MainActor static func problem(_ error: Error) -> String {
        guard let error = error as? AgentsError else { return CloudStore.message(error) }
        switch error {
        case .NotFound: return "It's no longer there: it may have been deleted on another device."
        case let .InvalidArgument(message): return sentence(message)
        case let .Unsupported(_, _, message): return sentence(message)
        case let .Offline(_, message): return sentence(message)
        case let .Refused(message): return sentence(message)
        case .Network: return "Couldn't reach Wavex. Check your connection and try again."
        case .Auth: return "Your sign-in has expired. Sign in again and try once more."
        case let .Internal(message): return sentence("Something went wrong: \(message)")
        }
    }

    // MARK: MCP requests

    /// The server an MCP request names: its name where it adds one, else the
    /// server's id.
    static func mcpServer(_ request: RequestView) -> String? {
        if let name = request.mcpDetail?.name { return name }
        for field in ["name", "preset", "server"] {
            if let line = request.lines.first(where: { $0.field == field }), !line.value.isEmpty { return line.value }
        }
        return request.serverId
    }

    static func mcpTitle(_ item: NeedsYouItem) -> String {
        guard let request = item.request, let change = request.mcpChange else { return item.title }
        let server = mcpServer(request).map { "MCP server “\($0)”" } ?? "an MCP server"
        return switch change {
        case .add: "Add \(server)"
        case .remove: "Remove \(server)"
        case .enable: "Turn on \(server)"
        case .disable: "Turn off \(server)"
        }
    }
}
