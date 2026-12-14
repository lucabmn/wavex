import UIKit

@MainActor
extension AppModel {
    func cloudHomeReady(_ home: String) -> Bool {
        connectivity?.state != .offline && connectivity?.state != .reconnecting &&
            client?.cloudAgentHome(home: home) == true
    }

    func sameCloudAgent(_ original: AgentView, client owner: CoreClient) -> Bool {
        guard owner === client, cloudHomeReady(original.homeDeviceId),
              let current = owner.agent(agentId: original.id) else { return false }
        return current.place == .cloud && current.homeDeviceId == original.homeDeviceId &&
            current.runDeviceId == original.runDeviceId && current.archived == original.archived
    }
}

/// One list per home, shared by its rows in the device tree. In the detail
/// view the same reader can also issue a command for the displayed machine.
@MainActor
final class PrivateCloudMachines {
    private struct Scope: Equatable {
        let client: ObjectIdentifier?
        let id: String
        let home: String
        let device: String
        let archived: Bool
        let ready: Bool
    }
    private var scope: [Scope] = []
    private var turn = 0
    private var polling: Task<Void, Never>?
    private var rows: [String: CloudAgentMachine] = [:]
    private var failures: [String: String] = [:]
    private(set) var busy = false

    func update(_ agents: [AgentView], app: AppModel, reload: @escaping @MainActor () -> Void) {
        let owner = app.client
        let targets = agents.filter { $0.place == .cloud }.map {
            Scope(client: owner.map(ObjectIdentifier.init), id: $0.id, home: $0.homeDeviceId, device: $0.runDeviceId,
                  archived: $0.archived, ready: app.cloudHomeReady($0.homeDeviceId))
        }
        let changed = scope != targets
        guard changed || polling == nil && !busy else { return }
        scope = targets
        turn += 1
        polling?.cancel()
        if changed {
            rows = [:]
            failures = [:]
        }
        busy = false
        let homes = Set(targets.filter(\.ready).map(\.home))
        guard let owner, !homes.isEmpty else { return }
        let request = turn
        polling = Task { @MainActor [weak self, weak app, weak owner] in
            while !Task.isCancelled {
                guard let self, let app, let owner, app.client === owner, turn == request else { return }
                for home in homes {
                    guard !Task.isCancelled, turn == request, app.client === owner else { return }
                    let result: Result<[CloudAgentMachine], Error>
                    do { result = .success(try await owner.cloudAgentMachines(home: home)) }
                    catch { result = .failure(error) }
                    guard !Task.isCancelled, turn == request, app.client === owner else { return }
                    if app.cloudHomeReady(home) {
                        for target in targets where target.home == home {
                            guard let agent = owner.agent(agentId: target.id), agent.runDeviceId == target.device,
                                  agent.archived == target.archived, agent.homeDeviceId == home else { continue }
                            switch result {
                            case let .success(list):
                                rows[target.id] = list.first { $0.agentId == target.id }
                                failures[target.id] = nil
                            case let .failure(error):
                                rows[target.id] = nil
                                failures[target.id] = AgentEdits.problem(error)
                            }
                        }
                    }
                    reload()
                }
                try? await Task.sleep(nanoseconds: 20_000_000_000)
            }
        }
    }

    func description(_ agent: AgentView) -> String {
        let row = rows[agent.id]
        let machine = row?.deviceId.nonEmpty ?? agent.runDeviceId.nonEmpty ?? "Cloud"
        let ready = scope.first { $0.id == agent.id }?.ready == true
        let status = ready ? failures[agent.id] ?? row?.status ?? "Checking Cloud…" : "Connect or update Wavex on the home computer."
        return "\(machine) · Managed by \(agent.homeDeviceName ?? agent.homeDeviceId)\n\(status)"
    }

    func action(_ id: String) -> String? {
        guard !busy, let command = rows[id]?.command else { return nil }
        switch command {
        case .wake: return "Wake"
        case .sleep: return "Sleep"
        default: return "Retry"
        }
    }

    func request(_ agent: AgentView, app: AppModel, host: UIViewController, reload: @escaping @MainActor () -> Void) {
        guard let owner = app.client, let row = rows[agent.id], let command = row.command else { return }
        let request = turn
        let perform = { @MainActor [weak self, weak host] in
            guard let self, let host, !self.busy, request == self.turn, row == self.rows[agent.id],
                  app.sameCloudAgent(agent, client: owner) else { return }
            self.polling?.cancel()
            self.polling = nil
            self.turn += 1
            let asked = self.turn
            self.busy = true
            reload()
            Task { @MainActor in
                defer {
                    if self.turn == asked {
                        self.busy = false
                        reload()
                    }
                }
                guard self.turn == asked, app.sameCloudAgent(agent, client: owner) else { return }
                do {
                    let next = try await owner.cloudAgentAction(home: agent.homeDeviceId, agentId: agent.id,
                                                                device: row.deviceId, command: command)
                    guard self.turn == asked, app.sameCloudAgent(agent, client: owner) else { return }
                    self.rows[agent.id] = next
                } catch {
                    guard self.turn == asked, app.client === owner else { return }
                    Toast.show(AgentEdits.problem(error), in: host.view.window)
                }
            }
        }
        guard let warning = AgentEdits.cloudWarning(command) else { perform(); return }
        let fresh = command == .startFresh
        let title = fresh ? "Start with an empty Cloud machine?" : "Set up this agent's Cloud machine?"
        let alert = UIAlertController(title: title, message: warning, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: fresh ? "Start fresh" : "Set up machine", style: fresh ? .destructive : .default) { _ in perform() })
        host.present(alert, animated: true)
    }
}
