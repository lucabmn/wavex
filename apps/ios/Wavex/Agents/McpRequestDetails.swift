import UIKit

/// What a request about a device's MCP servers says, in the words the
/// request page shows. A local server is a program the device would start
/// itself, so its whole command is shown before it can be approved.
enum McpRequestText {
    static func kind(_ kind: McpServerKind) -> String {
        switch kind {
        case .local: "Program on that computer"
        case .remote: "Remote server"
        case .preset: "Ready-made server"
        }
    }

    /// The facts above the command, label first; empty values are left out.
    static func facts(_ detail: McpRequestDetail, deviceName: String?) -> [(String, String)] {
        var facts: [(String, String)] = []
        if let serverKind = detail.kind { facts.append(("Kind", Self.kind(serverKind))) }
        if let name = detail.name { facts.append(("Name", name)) }
        if let preset = detail.preset { facts.append(("Preset", preset)) }
        if let url = detail.url { facts.append(("Address", url)) }
        if let auth = detail.authKind { facts.append(("Authentication", auth)) }
        if let account = detail.accountLabel { facts.append(("Account", account)) }
        if let server = detail.server { facts.append(("Server", server)) }
        if let enabled = detail.enabled { facts.append(("Change", enabled ? "Turn on" : "Turn off")) }
        if let device = deviceName { facts.append(("Computer", device)) }
        if let chat = detail.chatTitle ?? detail.chatId { facts.append(("Asked in", chat)) }
        return facts
    }

    /// Said under a local server's command, before the answer.
    static func runsNote(deviceName: String?) -> String {
        "If you approve, \(deviceName ?? "that computer") starts this program and keeps it running as the user Wavex runs as there, with that user's access to its files and network."
    }

    /// Whether this request starts a program on its computer when approved.
    static func runsCommand(_ detail: McpRequestDetail?) -> Bool {
        detail?.commandLine != nil && (detail?.kind == .local || detail?.enabled == true)
    }
}

/// A command shown whole: fixed-width, wrapped, and selectable.
final class McpCommandCell: UICollectionViewListCell {
    private let label = UILabel()
    private let textView = UITextView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        label.font = Fonts.ui(.sans, 13)
        label.textColor = Palette.secondary
        label.text = "Command"
        textView.isEditable = false
        textView.isSelectable = true
        textView.isScrollEnabled = false
        textView.backgroundColor = .clear
        textView.textContainerInset = .zero
        textView.textContainer.lineFragmentPadding = 0
        textView.textContainer.lineBreakMode = .byCharWrapping
        textView.font = Fonts.ui(.mono, 14)
        textView.textColor = Palette.text
        textView.accessibilityIdentifier = "request-command-text"
        let stack = UIStackView(arrangedSubviews: [label, textView])
        stack.axis = .vertical
        stack.spacing = 4
        stack.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(stack)
        let margins = contentView.layoutMarginsGuide
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: margins.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: margins.trailingAnchor),
            stack.topAnchor.constraint(equalTo: margins.topAnchor, constant: 4),
            stack.bottomAnchor.constraint(equalTo: margins.bottomAnchor, constant: -4),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(_ command: String) {
        textView.text = command
        textView.accessibilityValue = command
    }
}
