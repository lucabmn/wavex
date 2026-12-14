import UIKit

/// How a team's rows read on screen. A team is beside the person's own
/// account and never part of it, so its words are kept here.
enum TeamLabels {
    static let unsynced = "Showing the last saved state"
    static let noChatRight = "A team admin has to give you the right to use this agent before you can chat with it."
    static let goneChat = "This chat is no longer shared with you."

    static func sameClient(_ owner: AnyObject?, active: AnyObject?) -> Bool {
        guard let owner else { return false }
        return owner === active
    }

    // Losing the right to read is different from losing the right to write.
    static func transcriptVisible(org: String?, current: String?, reason: TeamChatReadOnly?) -> Bool {
        org == nil || (org == current && reason != .noRight)
    }

    static func name(_ team: TeamView) -> String {
        team.name?.nonEmpty ?? "Team"
    }

    static func closedOut(_ reason: String) -> String {
        reason.nonEmpty ?? "You're no longer in this team."
    }

    static let archivedNote = "This agent was archived. You can still read your chats with it."
    static let homelessNote = "This agent's device isn't available. You can still read your chats with it."
    static let newSince = "New since you agreed"

    /// Why no chat can be started with the agent: put away, without a
    /// device, or not given to use.
    static func noChat(_ agent: TeamAgentView) -> String {
        if agent.archived { return archivedNote }
        if agent.homeMissing { return homelessNote }
        return noChatRight
    }

    /// How it is doing. Not reachable only where the team says its machine
    /// is away; while that isn't known, nothing is claimed.
    static func status(_ agent: TeamAgentView) -> String {
        agent.reach == .unreachable ? "Not reachable" : AgentLabels.status(agent.status)
    }

    /// What keeps the member from chatting with it, where something does.
    static func standing(_ agent: TeamAgentView) -> String? {
        if agent.archived { return "Archived" }
        if agent.homeMissing { return "Device not available" }
        return agent.canChat ? nil : "View only"
    }

    /// Role, then how it is doing. Where its machine is, a member isn't told.
    static func summary(_ agent: TeamAgentView, secondary: UIColor = Palette.secondary) -> NSAttributedString {
        let font = Fonts.ui(.sans, 13)
        let text = NSMutableAttributedString()
        if let role = agent.role {
            text.append(NSAttributedString(string: role + "\n", attributes: [.font: font, .foregroundColor: secondary]))
        }
        text.append(NSAttributedString(
            string: status(agent),
            attributes: [.font: Fonts.ui(.sansMedium, 13), .foregroundColor: AgentLabels.tone(agent.status)]
        ))
        if let standing = standing(agent) {
            text.append(NSAttributedString(string: " · " + standing, attributes: [.font: font, .foregroundColor: secondary]))
        }
        return text
    }

    static func chatTitle(_ chat: TeamChatView) -> String {
        chat.title.nonEmpty ?? "New chat"
    }

    /// A chat the agent started sits under the member's chat it came from.
    static func isStarted(_ chat: TeamChatView) -> Bool {
        chat.id != chat.threadId
    }

    /// A chat the agent started that is listed without the chat it came
    /// from: one put away by itself.
    static func isLoose(_ chat: TeamChatView, in listed: [TeamChatView]) -> Bool {
        isStarted(chat) && !listed.contains { $0.id == chat.threadId }
    }

    /// Under a loose chat's title: who started it and in which chat, where
    /// that chat is known.
    static func looseChatDetail(_ chat: TeamChatView, agent: TeamAgentView) -> String? {
        guard let thread = agent.chats.first(where: { $0.id == chat.threadId }) else { return chatDetail(chat, agent: agent) }
        return "Started by \(agent.name) in \u{201C}\(chatTitle(thread))\u{201D} · Read only"
    }

    /// Under a chat's title: who started it, or that it is only read now,
    /// or else its last words.
    static func chatDetail(_ chat: TeamChatView, agent: TeamAgentView) -> String? {
        guard chat.readOnly else { return chat.preview?.nonEmpty }
        switch chat.readOnlyReason {
        case .startedByAgent?, nil:
            return "Started by \(agent.name) · Read only"
        case .agentArchived?, .agentHomeless?:
            return ["Read only", chat.preview?.nonEmpty].compactMap { $0 }.joined(separator: " · ")
        case .noRight?:
            return "Can't be opened"
        }
    }

    /// Whether the chat can't be opened at all: its agent is one the member
    /// may not use, and the team gives none of the chat to read.
    static func isClosed(_ chat: TeamChatView) -> Bool {
        chat.readOnlyReason == .noRight
    }

    /// In place of the composer, in a chat that is only read.
    static func readOnly(_ why: TeamChatReadOnly?, agent: String) -> String {
        switch why {
        case .startedByAgent?, nil:
            return "\(agent) started this chat. You can read it, but not write in it."
        case .agentArchived?:
            return "\(agent) was archived. You can read this chat, but not write in it."
        case .agentHomeless?:
            return "\(agent)'s device isn't available. You can read this chat, but not write in it."
        case .noRight?:
            return noRight(agent: agent)
        }
    }

    /// Said of a chat whose agent the member may not use, in place of it.
    static func noRight(agent: String) -> String {
        "You aren't allowed to use \(agent), so this chat can't be opened. You can archive or delete it."
    }

    /// What the core said when something was written into a chat that is
    /// only read.
    static func readOnlyRefusal(_ why: TeamChatReadOnly) -> String {
        switch why {
        case .startedByAgent: return "The agent started this chat. It can be read, not written in."
        case .agentArchived: return "This agent was archived. Its chats can be read, not written in."
        case .agentHomeless: return "This agent's device isn't available. Its chats can be read, not written in."
        case .noRight: return "You aren't allowed to use this agent. Its chats can be archived or deleted, not opened."
        }
    }

    /// The words for `CoreError.ReadOnly`, or nil for any other error.
    static func readOnlyError(_ error: Error) -> String? {
        guard case let CoreError.ReadOnly(why, _) = error else { return nil }
        return readOnlyRefusal(why)
    }

    static func consentNote(_ agent: TeamAgentView) -> String {
        "\(agent.name) only reads from your connected accounts and never changes anything there, and only in your own chats with it."
    }

    /// Whether the member may say yes to the agent reading their connected
    /// accounts: given to use, and not put away.
    static func mayConsent(_ agent: TeamAgentView) -> Bool {
        agent.right != .see && !agent.archived
    }

    /// The apps the member is asked about before their first yes, and the
    /// ones that yes is then for.
    static func appsToAsk(_ agent: TeamAgentView) -> [String] {
        agent.integrations
    }

    static func appList(_ apps: [String]) -> String {
        apps.isEmpty ? "None" : apps.joined(separator: ", ")
    }

    static func glyph(_ indicator: ChatIndicator) -> StatusGlyph.Kind {
        switch indicator {
        case .working, .waiting: .spinner
        case .awaitingInput: .dot(StatusTone.input)
        case .errored: .dot(StatusTone.failed)
        case .completed: .check(StatusTone.done)
        case .idle: .dot(StatusTone.idle)
        }
    }

    /// Why something asked of a team wasn't done: a name for it, and the
    /// team's own sentence where it gave one.
    struct Problem: Equatable {
        let title: String
        let detail: String?
    }

    static func refusal(_ what: TeamRefusal?) -> String {
        guard let what else { return "The team didn't allow this" }
        switch what {
        case .notGranted: return "You may see this agent, but not use it"
        case .startedChat: return "This chat was started by the agent"
        case .notOwnChat: return "This chat belongs to another member"
        case .noChat: return "This chat is no longer there"
        case .deletedChat: return "This chat was deleted"
        case .chatExists: return "This chat already exists"
        case .noAgent: return "This agent is no longer on the team"
        case .agentArchived: return "This agent was archived"
        case .agentHomeless: return "This agent's device isn't available"
        case .chatIdTaken: return "Couldn't start the chat"
        case .memberQuota: return "Your space for files in this team is full"
        case .notAMembersToWrite, .chatField, .notAgentsHost, .chatId, .movedChat, .hostsOnly:
            return "Members can't change this"
        }
    }

    /// Under a refusal: the team's own sentence, except where what it gives
    /// is a code or a rule of its own rather than words for the member.
    static func refusalDetail(_ what: TeamRefusal?, said message: String) -> String? {
        switch what {
        case .chatIdTaken?: return "Try again. A new attempt starts a different chat."
        case .memberQuota?: return "Your files wait until the agent's device collects them, which frees the space. Try again once it has, or send your message without files."
        default: return message.nonEmpty
        }
    }

    static func problem(_ error: Error) -> Problem {
        if let readOnly = readOnlyError(error) {
            return Problem(title: "You can only read this chat", detail: readOnly)
        }
        guard let error = error as? TeamError else {
            return Problem(title: "Couldn't do that", detail: "Try again.")
        }
        switch error {
        case let .Refused(what, message):
            return Problem(title: refusal(what), detail: refusalDetail(what, said: message))
        case let .Rejected(what, message):
            return Problem(title: refusal(what), detail: refusalDetail(what, said: message))
        case .Unanswered:
            return Problem(title: "No answer from the team", detail: "Nothing was sent. Try again when you're connected.")
        case let .ClosedOut(message):
            return Problem(title: "You're no longer in this team", detail: message.nonEmpty)
        case .NoTeam:
            return Problem(title: "This team is no longer here", detail: nil)
        case .NotFound:
            return Problem(title: "This is no longer there", detail: "The list shows what the team has now.")
        case let .InvalidArgument(message):
            return Problem(title: "That can't be used", detail: message.nonEmpty)
        case let .Network(message):
            return Problem(title: "Couldn't reach the team", detail: message.nonEmpty)
        case let .Auth(message):
            return Problem(title: "Sign in again", detail: message.nonEmpty)
        case let .Internal(message):
            return Problem(title: "Something went wrong", detail: message.nonEmpty)
        }
    }
}

extension UIViewController {
    /// Says what a team refused or didn't answer. By now the page behind it
    /// already shows what the team has.
    func showTeamProblem(_ error: Error) {
        NSLog("team: \(error)")
        let problem = TeamLabels.problem(error)
        let alert = UIAlertController(title: problem.title, message: problem.detail, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        alert.view.accessibilityIdentifier = "team-problem"
        (presentedViewController ?? self).present(alert, animated: true)
    }
}
