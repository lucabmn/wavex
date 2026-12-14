import UIKit

/// What the person does to their machines from the phone: starting,
/// stopping and making anew a sandbox, and adding or removing a server.
/// The words are the desktop's (`agents.machine`, `devices.servers` there).
@MainActor
enum DeviceActions {
    // MARK: Sandboxes

    static func label(_ action: SandboxAction) -> String {
        switch action {
        case .start: "Start"
        case .stop: "Stop"
        case .retry: "Try again"
        }
    }

    static func symbol(_ action: SandboxAction) -> String {
        switch action {
        case .start: "play"
        case .stop: "stop"
        case .retry: "arrow.clockwise"
        }
    }

    /// How a sandbox stands, in words.
    static func state(_ state: SandboxRunState) -> String {
        switch state {
        case .creating: "Making its sandbox…"
        case .running: "Its sandbox is running"
        case .stopped: "Its sandbox is stopped"
        case .failed: "Its sandbox couldn't be started"
        }
    }

    /// What can be done to a sandbox as it stands.
    static func actions(for state: SandboxRunState) -> [SandboxAction] {
        switch state {
        case .creating: []
        case .running: [.stop]
        case .stopped: [.start]
        case .failed: [.retry]
        }
    }

    /// The sandbox's actions as its computer has it now, asked when the menu
    /// opens: the computer keeps it, so only it knows how it stands.
    static func sandboxMenu(app: AppModel, keeper: String, keeperName: String, sandbox: String, host: UIViewController, done: @escaping () -> Void) -> UIMenuElement {
        UIDeferredMenuElement.uncached { [weak host] completion in
            Task { @MainActor in
                guard let client = app.client else {
                    completion([])
                    return
                }
                do {
                    let listed = try await client.listSandboxes(computerId: keeper)
                    guard let found = listed.sandboxes.first(where: { $0.deviceId == sandbox }) else {
                        let why = listed.unavailable.map(AgentEdits.sentence) ?? "\(keeperName) doesn't keep this sandbox any more."
                        completion([UIAction(title: why, attributes: .disabled) { _ in }])
                        return
                    }
                    var items: [UIMenuElement] = [UIAction(title: state(found.state), subtitle: found.error, attributes: .disabled) { _ in }]
                    items += actions(for: found.state).map { action in
                        UIAction(title: label(action), image: UIImage(systemName: symbol(action))) { _ in
                            guard let host else { return }
                            run(app: app, keeper: keeper, sandbox: sandbox, action: action, host: host, done: done)
                        }
                    }
                    completion([UIMenu(title: "", options: .displayInline, children: items)])
                } catch {
                    completion([UIAction(title: AgentEdits.problem(error), attributes: .disabled) { _ in }])
                }
            }
        }
    }

    static func run(app: AppModel, keeper: String, sandbox: String, action: SandboxAction, host: UIViewController, done: @escaping () -> Void) {
        guard let client = app.client else { return }
        Task { @MainActor in
            do {
                _ = try await client.sandboxAction(computerId: keeper, sandboxId: sandbox, action: action)
                app.workspaceDidChange()
                done()
            } catch {
                // An old or switched-off computer says so in a sentence of its own.
                let alert = UIAlertController(title: "That didn't work", message: AgentEdits.problem(error), preferredStyle: .alert)
                alert.addAction(UIAlertAction(title: "OK", style: .default))
                host.present(alert, animated: true)
            }
        }
    }

    // MARK: Servers

    static let addBody = "For a computer with no screen to sign in on. You get a code to enter there."
    static let codeBody = "Run this on the server, with Wavex installed there."

    static func loginLine(_ code: String) -> String { "wavex login --code \(code)" }

    static func expires(_ expiresAtMs: Int64, now: Date = Date()) -> String {
        let minutes = max(1, Int(((Double(expiresAtMs) / 1000) - now.timeIntervalSince1970) / 60 + 0.5))
        return "The code works once and runs out in \(minutes) \(minutes == 1 ? "minute" : "minutes")."
    }

    static func removeTitle(_ name: String) -> String { "Remove “\(name)”?" }

    static func removeBody(agents: [String]) -> String {
        let tail = "Its chats stay, so you can still read them, and nothing on the server itself is deleted."
        let head = "It is signed out and can't reach your account any more."
        guard !agents.isEmpty else { return "\(head) \(tail)" }
        let names = ListFormatter.localizedString(byJoining: agents)
        let lives = agents.count == 1
            ? "\(names) lives on it and needs another computer before it can work again."
            : "\(names) live on it and need another computer before they can work again."
        return "\(head) \(lives) \(tail)"
    }

    /// Asks for an optional name, adds the server, and shows the line to
    /// sign it in with.
    static func addServer(app: AppModel, host: UIViewController, done: @escaping () -> Void) {
        let alert = UIAlertController(title: "Add a server", message: addBody, preferredStyle: .alert)
        alert.addTextField { field in
            field.placeholder = "Name (optional)"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.accessibilityIdentifier = "add-server-name"
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Get a code", style: .default) { [weak alert, weak host] _ in
            let name = alert?.textFields?.first?.text?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
            guard let host, let client = app.client else { return }
            Task { @MainActor in
                do {
                    let added = try await client.addServer(name: name)
                    done()
                    showCode(added, host: host)
                } catch {
                    let failed = UIAlertController(title: "Couldn't add the server", message: AgentEdits.problem(error), preferredStyle: .alert)
                    failed.addAction(UIAlertAction(title: "OK", style: .default))
                    host.present(failed, animated: true)
                }
            }
        })
        host.present(alert, animated: true)
    }

    static func showCode(_ added: AddedServer, host: UIViewController) {
        let line = loginLine(added.code)
        let alert = UIAlertController(title: "Sign in on the server", message: "\(codeBody)\n\n\(line)\n\n\(expires(added.expiresAtMs))", preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Copy the command", style: .default) { _ in
            UIPasteboard.general.string = line
        })
        alert.addAction(UIAlertAction(title: "Done", style: .cancel))
        alert.view.accessibilityIdentifier = "server-code"
        host.present(alert, animated: true)
    }

    /// Asks before sending the server away, naming the agents that live on it.
    static func removeServer(app: AppModel, deviceId: String, name: String, host: UIViewController, done: @escaping () -> Void) {
        guard let client = app.client else { return }
        Task { @MainActor in
            let names = Dictionary((app.agents?.agents ?? []).map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
            let listed = try? await client.listServers()
            let living = listed?.first(where: { $0.deviceId == deviceId })?.agentIds ?? []
            let alert = UIAlertController(title: removeTitle(name), message: removeBody(agents: living.compactMap { names[$0] }), preferredStyle: .alert)
            alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            alert.addAction(UIAlertAction(title: "Remove server", style: .destructive) { [weak host] _ in
                Task { @MainActor in
                    do {
                        try await client.removeServer(deviceId: deviceId)
                        app.workspaceDidChange()
                        done()
                    } catch {
                        guard let host else { return }
                        let failed = UIAlertController(title: "Couldn't remove the server", message: AgentEdits.problem(error), preferredStyle: .alert)
                        failed.addAction(UIAlertAction(title: "OK", style: .default))
                        host.present(failed, animated: true)
                    }
                }
            })
            host.present(alert, animated: true)
        }
    }
}
