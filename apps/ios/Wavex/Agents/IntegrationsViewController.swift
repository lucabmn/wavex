import SafariServices
import UIKit

/// The person's accounts in other services (Outlook, SharePoint, …): which
/// are connected, connecting one in the browser, and disconnecting one.
/// Which agent may use which app is set on the agent itself.
final class IntegrationsViewController: UIViewController, UICollectionViewDelegate, SFSafariViewControllerDelegate {
    private let app: AppModel
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<String, Row>!
    private var workspaceToken: AnyObject?
    private var foregroundObserver: NSObjectProtocol?
    private var busy: String?
    private var problem: String?
    private var loading = false

    struct Row: Hashable {
        enum Kind: Hashable {
            case app(IntegrationState)
            case note
            case problem
        }

        let id: String
        var kind: Kind
        var title: String
        var detail: String?
        var busy = false
    }

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
        title = "Integrations"
        hidesBottomBarWhenPushed = true
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        if let foregroundObserver { NotificationCenter.default.removeObserver(foregroundObserver) }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        navigationItem.largeTitleDisplayMode = .never
        var config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
        config.backgroundColor = .clear
        config.footerMode = .supplementary
        collectionView = UICollectionView(frame: view.bounds, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: config))
        collectionView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        collectionView.backgroundColor = .clear
        collectionView.delegate = self
        view.addSubview(collectionView)

        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Row> { [weak self] cell, _, row in
            var c = UIListContentConfiguration.subtitleCell()
            c.text = row.title
            c.textProperties.font = Fonts.ui(.sansMedium, 16)
            c.textProperties.color = Palette.text
            c.secondaryText = row.detail
            c.secondaryTextProperties.font = Fonts.ui(.sans, 13)
            c.secondaryTextProperties.color = Palette.secondary
            c.textToSecondaryTextVerticalPadding = 3
            var accessories: [UICellAccessory] = []
            switch row.kind {
            case let .app(state):
                c.image = UIImage(systemName: IntegrationText.symbol(state))
                c.imageProperties.tintColor = IntegrationText.tone(state)
                if row.busy {
                    let spinner = UIActivityIndicatorView(style: .medium)
                    spinner.startAnimating()
                    accessories.append(.customView(configuration: .init(customView: spinner, placement: .trailing())))
                } else if let self, let menu = self.menu(row.id) {
                    accessories.append(.popUpMenu(menu, displayed: .always, options: .init(tintColor: Palette.accent)))
                }
            case .note:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.textProperties.color = Palette.secondary
            case .problem:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.image = UIImage(systemName: "exclamationmark.triangle")
                c.imageProperties.tintColor = Palette.danger
            }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.accessibilityIdentifier = "integration-\(row.id)"
        }
        let footer = UICollectionView.SupplementaryRegistration<UICollectionViewListCell>(elementKind: UICollectionView.elementKindSectionFooter) { [weak self] view, _, path in
            var c = UIListContentConfiguration.groupedFooter()
            if self?.dataSource.snapshot().sectionIdentifiers[path.section] == "apps" {
                c.text = IntegrationText.agentsNote
            }
            view.contentConfiguration = c
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { cv, path, row in
            cv.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }
        dataSource.supplementaryViewProvider = { cv, _, path in
            cv.dequeueConfiguredReusableSupplementary(using: footer, for: path)
        }
        reload()
        workspaceToken = app.observeWorkspace { [weak self] in self?.reload() }
        // Back from the browser: the core asks after a sign-in under way by
        // itself, and once more here.
        foregroundObserver = NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        refresh()
    }

    private func refresh() {
        guard !loading else { return }
        loading = true
        Task { @MainActor in
            await self.app.refreshIntegrations()
            self.loading = false
            self.reload()
        }
    }

    private func reload() {
        var s = NSDiffableDataSourceSnapshot<String, Row>()
        let view = app.integrations()
        if let problem {
            s.appendSections(["problem"])
            s.appendItems([Row(id: "problem", kind: .problem, title: problem)])
        }
        guard let view, view.known else {
            s.appendSections(["note"])
            s.appendItems([Row(id: "loading", kind: .note, title: view?.error.map(AgentEdits.sentence) ?? "Loading…")])
            dataSource.apply(s, animatingDifferences: false)
            return
        }
        guard view.available, !view.apps.isEmpty else {
            s.appendSections(["note"])
            s.appendItems([Row(id: "none", kind: .note, title: IntegrationText.unavailableTitle, detail: view.error.map(AgentEdits.sentence) ?? IntegrationText.unavailableBody)])
            dataSource.apply(s, animatingDifferences: false)
            return
        }
        s.appendSections(["intro"])
        s.appendItems([Row(id: "intro", kind: .note, title: IntegrationText.description)])
        if let error = view.error {
            s.appendSections(["error"])
            s.appendItems([Row(id: "error", kind: .problem, title: "\(IntegrationText.failedTitle). \(AgentEdits.sentence(error))")])
        }
        s.appendSections(["apps"])
        s.appendItems(view.apps.map { app in
            Row(
                id: app.id,
                kind: .app(app.state),
                title: app.name,
                detail: IntegrationText.state(app, connecting: view.connecting == app.id),
                busy: busy == app.id
            )
        })
        dataSource.apply(s, animatingDifferences: false)
    }

    private func menu(_ appId: String) -> UIMenu? {
        guard let app = app.integrations()?.apps.first(where: { $0.id == appId }) else { return nil }
        var actions: [UIMenuElement] = []
        switch app.state {
        case .notConnected:
            actions.append(UIAction(title: IntegrationText.connect, image: UIImage(systemName: "link")) { [weak self] _ in self?.connect(app) })
        case .pending:
            actions.append(UIAction(title: IntegrationText.signIn, image: UIImage(systemName: "person.badge.key")) { [weak self] _ in self?.connect(app) })
        case .broken:
            actions.append(UIAction(title: IntegrationText.reconnect, image: UIImage(systemName: "arrow.clockwise")) { [weak self] _ in self?.connect(app) })
        case .connected:
            break
        }
        if app.connectionId != nil, app.state == .connected || app.state == .broken {
            actions.append(UIAction(title: IntegrationText.disconnect, image: UIImage(systemName: "xmark.circle"), attributes: .destructive) { [weak self] _ in self?.confirmDisconnect(app) })
        }
        return actions.isEmpty ? nil : UIMenu(title: app.name, children: actions)
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool { false }

    private func connect(_ integration: IntegrationApp) {
        guard busy == nil, let client = app.client else { return }
        busy = integration.id
        problem = nil
        reload()
        Task { @MainActor in
            defer {
                self.busy = nil
                self.reload()
            }
            do {
                let link = try await client.connectIntegration(app: integration.id)
                guard let url = URL(string: link) else { return }
                let safari = SFSafariViewController(url: url)
                safari.delegate = self
                self.present(safari, animated: true)
            } catch {
                self.problem = "\(IntegrationText.connectFailed). \(AgentEdits.problem(error))"
            }
        }
    }

    func safariViewControllerDidFinish(_ controller: SFSafariViewController) {
        refresh()
    }

    private func confirmDisconnect(_ integration: IntegrationApp) {
        guard let connection = integration.connectionId else { return }
        let alert = UIAlertController(title: IntegrationText.disconnectTitle(integration.name), message: IntegrationText.disconnectBody, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: IntegrationText.disconnect, style: .destructive) { [weak self] _ in
            self?.disconnect(integration.id, connection)
        })
        present(alert, animated: true)
    }

    private func disconnect(_ appId: String, _ connection: String) {
        guard busy == nil, let client = app.client else { return }
        busy = appId
        problem = nil
        reload()
        Task { @MainActor in
            do {
                try await client.disconnectIntegration(connectionId: connection)
            } catch {
                self.problem = "\(IntegrationText.disconnectFailed). \(AgentEdits.problem(error))"
            }
            self.busy = nil
            self.reload()
        }
    }
}

/// The desktop's words for integrations (`settings.integrations` there).
enum IntegrationText {
    static let description = "Connect your accounts in other services, and your agents can work there as you. They read on their own; anything that changes something asks you first."
    static let agentsNote = "Which agent may use which app is set on the agent itself."
    static let connect = "Connect"
    static let signIn = "Sign in"
    static let reconnect = "Connect again"
    static let disconnect = "Disconnect"
    static let connectFailed = "Couldn't start connecting"
    static let disconnectFailed = "Couldn't disconnect"
    static let failedTitle = "Couldn't load your integrations"
    static let unavailableTitle = "No integrations here"
    static let unavailableBody = "Sign in to Wavex to connect your accounts. A workspace that stays on this device has none."
    static let disconnectBody = "Your agents can no longer work there, and Wavex gives up its access. You can connect it again at any time."

    static func disconnectTitle(_ name: String) -> String { "Disconnect \(name)?" }

    static func state(_ app: IntegrationApp, connecting: Bool) -> String {
        if connecting, app.state != .connected { return "Waiting for you to finish signing in" }
        switch app.state {
        case .connected: return "Connected"
        case .notConnected: return "Not connected"
        case .pending: return "Waiting for you to finish signing in"
        case .broken: return "No longer works: connect it again"
        }
    }

    static func symbol(_ state: IntegrationState) -> String {
        switch state {
        case .connected: "checkmark.circle.fill"
        case .notConnected: "circle"
        case .pending: "clock"
        case .broken: "exclamationmark.triangle"
        }
    }

    static func tone(_ state: IntegrationState) -> UIColor {
        switch state {
        case .connected: Palette.success
        case .notConnected: Palette.tertiary
        case .pending: Palette.secondary
        case .broken: Palette.danger
        }
    }
}
