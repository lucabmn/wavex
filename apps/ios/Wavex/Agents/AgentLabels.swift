import UIKit

enum AgentLabels {
    static func status(_ status: AgentStatus) -> String {
        switch status {
        case .needsYou: "Needs you"
        case .failed: "Failed"
        case .working: "Working"
        case .done: "Done"
        case .idle: "Idle"
        case .asleep: "Asleep"
        case .offline: "Offline"
        }
    }

    static func tone(_ status: AgentStatus) -> UIColor {
        switch status {
        case .needsYou: Palette.warning
        case .failed: Palette.danger
        case .working: Palette.accent
        case .done: Palette.success
        case .idle, .asleep, .offline: Palette.tertiary
        }
    }

    static func place(_ agent: AgentView) -> String {
        let home = agent.homeDeviceName ?? "Unknown device"
        return switch agent.place {
        case .host: "On \(home)"
        case .sandbox: "Sandbox on \(home)"
        case .cloud: "Cloud, from \(home)"
        case .unknown: home
        }
    }

    static func summary(_ agent: AgentView, secondary: UIColor = Palette.secondary) -> NSAttributedString {
        let font = Fonts.ui(.sans, 13)
        let text = NSMutableAttributedString()
        if let role = agent.role {
            text.append(NSAttributedString(string: role + "\n", attributes: [.font: font, .foregroundColor: secondary]))
        }
        text.append(NSAttributedString(string: status(agent.status), attributes: [.font: Fonts.ui(.sansMedium, 13), .foregroundColor: tone(agent.status)]))
        text.append(NSAttributedString(string: " · " + place(agent), attributes: [.font: font, .foregroundColor: secondary]))
        return text
    }

    static let lanes: [TaskLane] = [.todo, .doing, .waiting, .blocked, .done]

    static func lane(_ lane: TaskLane) -> String {
        switch lane {
        case .todo: "To do"
        case .doing: "In progress"
        case .waiting: "Waiting for you"
        case .blocked: "Blocked"
        case .done: "Done"
        }
    }

    static func needTitle(_ item: NeedsYouItem) -> String {
        if item.kind == .mcpRequest { return AgentEdits.mcpTitle(item) }
        guard item.kind == .agentRequest, let request = item.request, let change = request.change else { return item.title }
        let app = request.appName ?? request.app ?? "an integration"
        let server = request.serverId.map { " \($0)" } ?? ""
        return switch change {
        case .create: "Add agent “\(item.title)”"
        case .update: "Change agent “\(item.title)”"
        case .archive: "Archive agent “\(item.title)”"
        case .allowIntegration: "Let “\(item.title)” use \(app)"
        case .allowMcpServer: "Let “\(item.title)” use the MCP server\(server)"
        case .delete: "Delete agent “\(item.title)”"
        }
    }

    /// What deleting an agent takes for good, said where a request to
    /// delete one is answered, as on the desktop (`agents.requests.delete_note`).
    static let deleteRequestNote = "Deleting this agent permanently removes its settings and any sandbox or Cloud machine, including all files on that machine. Cloud charges stop when deletion completes."

    static func needDetail(_ item: NeedsYouItem) -> String {
        var parts: [String] = []
        if let agent = item.agentName { parts.append(agent) }
        if item.kind == .integrationRequest, let app = item.request?.appName ?? item.request?.app { parts.append(app) }
        if item.kind == .mcpRequest, let device = item.request?.deviceName { parts.append("On \(device)") }
        let kind: String = switch item.kind {
        case .integrationRequest, .agentRequest, .mcpRequest: "Needs approval"
        case .asks: "Asks you"
        case .failed: "Failed"
        case .done: "Finished"
        }
        parts.append(kind)
        if item.main { parts.append("Main chat") }
        return parts.joined(separator: " · ")
    }

    static func needSymbol(_ kind: NeedsYouKind) -> String {
        switch kind {
        case .integrationRequest: "puzzlepiece.extension"
        case .agentRequest: "person.crop.circle.badge.questionmark"
        case .mcpRequest: "server.rack"
        case .asks: "questionmark.bubble"
        case .failed: "exclamationmark.triangle"
        case .done: "checkmark.circle"
        }
    }

    static func needTone(_ kind: NeedsYouKind) -> UIColor {
        switch kind {
        case .integrationRequest, .agentRequest, .mcpRequest, .asks: Palette.warning
        case .failed: Palette.danger
        case .done: Palette.success
        }
    }

    static func outcome(_ outcome: RequestOutcome) -> String {
        switch outcome.status {
        case .approved: "Approved"
        case .declined: "Declined"
        case .failed: outcome.error.map { "Approved, but it couldn't be done: \($0)" } ?? "Approved, but it couldn't be done."
        case .pending: "Still waiting. Try again."
        }
    }

    static func placement(_ placement: DevicePlacement) -> String {
        switch placement {
        case .preferred: "Preferred"
        case .normal: "Normal"
        case .rare: "Rarely"
        case .manual: "Only by hand"
        }
    }

    static func placementDetail(_ placement: DevicePlacement) -> String {
        switch placement {
        case .preferred: "First choice for new agents"
        case .normal: "Used like any other computer"
        case .rare: "Only when no other computer is free"
        case .manual: "Never chosen automatically"
        }
    }

    static let placements: [DevicePlacement] = [.preferred, .normal, .rare, .manual]

    static func presence(_ device: DeviceNode, now: Date = Date()) -> String {
        if device.isSelf { return "This device" }
        if device.online { return "Online" }
        guard let seen = device.lastSeenMs else { return "Offline" }
        let label = relativeTimeLabel(atMs: seen, nowMs: Int64(now.timeIntervalSince1970 * 1000))
        return label == "now" ? "Last seen just now" : "Last seen \(label) ago"
    }

    static func deviceSymbol(_ kind: DeviceKind) -> String {
        switch kind {
        case .computer: "desktopcomputer"
        case .server: "server.rack"
        case .sandbox: "shippingbox"
        case .cloud: "cloud"
        case .phone: "iphone"
        }
    }

    static func deviceKind(_ kind: DeviceKind) -> String? {
        switch kind {
        case .server: "Server"
        case .sandbox: "Sandbox"
        case .cloud: "Cloud"
        case .computer, .phone: nil
        }
    }

    @MainActor static func badge(_ urgent: UInt32) -> UIBarButtonItem.Badge? {
        guard urgent > 0 else { return nil }
        var badge = UIBarButtonItem.Badge.count(Int(urgent))
        badge.backgroundColor = Palette.warning
        badge.foregroundColor = Palette.dual(.white, .black)
        return badge
    }

    static func hue(_ name: String) -> UIColor {
        let hex: UInt32 = switch name {
        case "red": 0xE4605B
        case "orange": 0xE07434
        case "amber": 0xD68D0A
        case "yellow": 0xC6A81C
        case "lime": 0x86B241
        case "green": 0x4DAE60
        case "emerald": 0x27AC7A
        case "teal": 0x18AA99
        case "cyan": 0x09A6B7
        case "sky": 0x149DD2
        case "blue": 0x4B8FF3
        case "indigo": 0x7584F4
        case "violet": 0x9579EE
        case "purple": 0xA971E3
        case "fuchsia": 0xC367C9
        case "pink": 0xD6629E
        case "rose": 0xE25E76
        default: 0x909097
        }
        return UIColor(hex: hex)
    }
}
