import UIKit

final class AgentsViewController: UIViewController, UICollectionViewDelegate {
    private let app: AppModel
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Section, Row>!
    private var workspaceToken: AnyObject?
    private var requestsToken: AnyObject?
    private var teamToken: AnyObject?
    private var agentsById: [String: AgentView] = [:]

    struct Section: Hashable {
        let id: String
        let title: String
    }

    struct Row: Hashable {
        enum Target: Hashable {
            case agent(String)
            case request(String)
            case chat(String)
            /// One of a team's agents: never one of the person's own.
            case teamAgent(org: String, agent: String)
            /// A line that only says something.
            case nothing
        }

        enum Done: Hashable {
            case dismiss(String)
            case seen(String)
            /// Brings an archived agent back.
            case restore(String)
        }

        let id: String
        var title: String
        var detail: String?
        var note: String?
        var agent: AgentView?
        var teamAgent: TeamAgentView?
        var symbol: String?
        var kind: NeedsYouKind?
        var target: Target
        var done: Done?
    }

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
        title = "Agents"
        let add = UIBarButtonItem(systemItem: .add, primaryAction: UIAction { [weak self] _ in self?.newAgent() })
        add.accessibilityIdentifier = "agents-new"
        add.accessibilityLabel = "New agent"
        let groups = UIBarButtonItem(image: UIImage(systemName: "folder"), primaryAction: UIAction { [weak self] _ in self?.manageGroups() })
        groups.accessibilityIdentifier = "agents-groups"
        groups.accessibilityLabel = "Groups"
        navigationItem.rightBarButtonItems = [add, groups]
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        navigationItem.largeTitleDisplayMode = .always
        var config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
        config.backgroundColor = .clear
        config.headerMode = .supplementary
        collectionView = UICollectionView(frame: view.bounds, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: config))
        collectionView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        collectionView.backgroundColor = .clear
        collectionView.delegate = self
        collectionView.accessibilityIdentifier = "agents-list"
        collectionView.refreshControl = UIRefreshControl(frame: .zero, primaryAction: UIAction { [weak self] _ in self?.pulled() })
        view.addSubview(collectionView)

        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Row> { [weak self] cell, _, row in
            var c = UIListContentConfiguration.subtitleCell()
            c.text = row.title
            c.textProperties.font = Fonts.ui(.sansMedium, 16)
            c.textProperties.color = Palette.text
            c.secondaryTextProperties.font = Fonts.ui(.sans, 13)
            c.secondaryTextProperties.color = Palette.secondary
            c.textToSecondaryTextVerticalPadding = 3
            c.directionalLayoutMargins.top = 10
            c.directionalLayoutMargins.bottom = 10
            var accessories: [UICellAccessory] = []
            if let agent = row.agent {
                c.secondaryAttributedText = AgentLabels.summary(agent)
                let avatar = AgentAvatarView(agent: agent, side: 40)
                accessories.append(.customView(configuration: .init(customView: avatar, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(40))))
                if agent.chief {
                    accessories.append(.label(text: "Chief", options: .init(tintColor: Palette.secondary, font: Fonts.ui(.sansMedium, 13))))
                }
                if case let .restore(id)? = row.done {
                    let button = CloudRow.rowButton("Bring back", prominent: false) { [weak self] in self?.finish(.restore(id)) }
                    button.isEnabled = agent.place != .cloud || self?.app.cloudHomeReady(agent.homeDeviceId) == true
                    button.accessibilityIdentifier = "agents-restore-\(id)"
                    accessories.append(.customView(configuration: .init(customView: button, placement: .trailing())))
                }
            } else if let agent = row.teamAgent {
                c.secondaryAttributedText = TeamLabels.summary(agent)
                let avatar = AgentAvatarView(team: agent, side: 40)
                accessories.append(.customView(configuration: .init(customView: avatar, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(40))))
            } else if row.target == .nothing {
                c.textProperties.font = Fonts.ui(.sans, 14)
                c.textProperties.color = Palette.secondary
            } else {
                c.secondaryText = [row.detail, row.note].compactMap { $0 }.joined(separator: "\n").nonEmpty
                if let symbol = row.symbol, let kind = row.kind {
                    c.image = UIImage(systemName: symbol)
                    c.imageProperties.tintColor = AgentLabels.needTone(kind)
                    c.imageProperties.reservedLayoutSize = CGSize(width: 28, height: 28)
                }
                if let done = row.done {
                    let button = CloudRow.rowButton("Done", prominent: false) { [weak self] in self?.finish(done) }
                    button.accessibilityIdentifier = "agents-done-\(row.id)"
                    accessories.append(.customView(configuration: .init(customView: button, placement: .trailing())))
                }
            }
            if row.target != .nothing { accessories.append(.disclosureIndicator()) }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.accessibilityIdentifier = "agents-\(row.id)"
        }
        let header = UICollectionView.SupplementaryRegistration<UICollectionViewListCell>(elementKind: UICollectionView.elementKindSectionHeader) { [weak self] view, _, path in
            var c = UIListContentConfiguration.groupedHeader()
            c.text = self?.dataSource.snapshot().sectionIdentifiers[path.section].title
            view.contentConfiguration = c
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { cv, path, row in
            cv.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }
        dataSource.supplementaryViewProvider = { cv, _, path in
            cv.dequeueConfiguredReusableSupplementary(using: header, for: path)
        }
        reload()
        workspaceToken = app.observeWorkspace { [weak self] in self?.reload() }
        teamToken = app.observeTeams { [weak self] in self?.reload() }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        // The teams are asked again whenever their sections come on screen.
        app.askTeams()
        if dataSource != nil { reload() }
        if requestsToken == nil { requestsToken = app.watchRequests() }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        requestsToken = nil
    }

    private func pulled() {
        app.askTeams()
        app.refreshRequests(force: true)
        app.refresh { [weak self] in self?.collectionView.refreshControl?.endRefreshing() }
    }

    /// A team's section: its agents as this member may know them, under the
    /// team's name and apart from the person's own. A team that shares no
    /// agent has no section; one that closed the member out says why.
    private func teamRows(_ team: TeamView) -> [Row] {
        if case let .closedOut(reason) = team.access {
            return [Row(id: "team-closed:\(team.orgId)", title: TeamLabels.closedOut(reason), target: .nothing)]
        }
        guard !team.agents.isEmpty else { return [] }
        var rows: [Row] = []
        if !team.synced {
            rows.append(Row(id: "team-stale:\(team.orgId)", title: TeamLabels.unsynced, target: .nothing))
        }
        rows += team.agents.map { agent in
            Row(id: "team:\(team.orgId):\(agent.id)", title: agent.name, teamAgent: agent, target: .teamAgent(org: team.orgId, agent: agent.id))
        }
        return rows
    }

    private func needRow(_ item: NeedsYouItem) -> Row? {
        let target: Row.Target
        var done: Row.Done?
        if item.request != nil {
            target = .request(item.id)
        } else if let chat = item.chatId {
            target = .chat(chat)
            if item.note != nil {
                done = .dismiss(chat)
            } else if item.kind == .failed || item.kind == .done {
                done = .seen(chat)
            }
        } else {
            return nil
        }
        // What a device said it can't take from here stays beside the request.
        let said = [item.note, app.requestProblems[item.id]].compactMap { $0 }.joined(separator: "\n")
        return Row(
            id: "need:\(item.id)",
            title: AgentLabels.needTitle(item),
            detail: AgentLabels.needDetail(item),
            note: said.nonEmpty,
            symbol: AgentLabels.needSymbol(item.kind),
            kind: item.kind,
            target: target,
            done: done
        )
    }

    private func reload() {
        let roster = app.agents
        let agents = roster?.agents ?? []
        agentsById = Dictionary(agents.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var s = NSDiffableDataSourceSnapshot<Section, Row>()
        var seen = Set<String>()
        func add(_ section: Section, _ rows: [Row]) {
            let rows = rows.filter { seen.insert($0.id).inserted }
            guard !rows.isEmpty else { return }
            s.appendSections([section])
            s.appendItems(rows, toSection: section)
        }
        func row(_ agent: AgentView) -> Row {
            Row(id: "agent:\(agent.id)", title: agent.name, agent: agent, target: .agent(agent.id))
        }

        add(Section(id: "needs", title: "Needs you"), (app.needsYou?.items ?? []).compactMap(needRow))
        add(Section(id: "chief", title: "Chief"), agents.filter(\.chief).map(row))
        var grouped = false
        for group in roster?.groups ?? [] {
            let members = group.agentIds.compactMap { agentsById[$0] }.filter { !$0.chief }
            guard !members.isEmpty else { continue }
            grouped = true
            add(Section(id: "group:\(group.id)", title: group.name), members.map(row))
        }
        add(Section(id: "rest", title: grouped ? "No group" : "Agents"), agents.map(row))
        add(Section(id: "archived", title: "Archived"), (roster?.archived ?? []).map { agent in
            Row(id: "agent:\(agent.id)", title: agent.name, agent: agent, target: .agent(agent.id), done: .restore(agent.id))
        })
        for team in app.teams {
            add(Section(id: "team:\(team.orgId)", title: TeamLabels.name(team)), teamRows(team))
        }
        dataSource.apply(s, animatingDifferences: false)

        if s.numberOfItems == 0 {
            var empty = UIContentUnavailableConfiguration.empty()
            empty.image = UIImage(systemName: "person.2")
            empty.text = "No agents yet"
            empty.secondaryText = "Create one here or in Wavex on your computer. They show up here with what they need from you."
            contentUnavailableConfiguration = empty
        } else {
            contentUnavailableConfiguration = nil
        }
    }

    private func finish(_ done: Row.Done) {
        switch done {
        case let .dismiss(chat): app.dismissNeeds(chat)
        case let .seen(chat): app.markDone(chat)
        case let .restore(agent):
            if let row = app.agent(agent), row.place == .cloud, let owner = app.client {
                Task { @MainActor [weak self] in
                    guard let self, owner === app.client else { return }
                    guard app.sameCloudAgent(row, client: owner) else {
                        Toast.show("Connect or update Wavex on the home computer.", in: view.window)
                        return
                    }
                    do {
                        try await owner.setCloudAgentArchived(home: row.homeDeviceId, agentId: agent, archived: false)
                    } catch {
                        if owner === app.client { Toast.show(AgentEdits.problem(error), in: view.window) }
                    }
                }
                return
            }
            do {
                try app.setAgentArchived(agent, false)
            } catch {
                NSLog("bring agent back failed: \(error)")
                Toast.show("Couldn't bring the agent back: \(AgentEdits.problem(error))", in: view.window)
            }
        }
        reload()
    }

    private func newAgent() {
        let editor = AgentEditorViewController(app: app, agent: nil) { [weak self] id in
            self?.showAgent(id, animated: true)
        }
        present(MainTabController.nav(editor), animated: true)
    }

    private func manageGroups() {
        navigationController?.pushViewController(AgentGroupsViewController(app: app), animated: true)
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool {
        dataSource.itemIdentifier(for: path).map { $0.target != .nothing } ?? false
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.target {
        case let .teamAgent(org, agent):
            navigationController?.pushViewController(TeamAgentViewController(app: app, orgId: org, agentId: agent), animated: true)
        case .nothing: break
        case let .agent(id): showAgent(id, animated: true)
        case let .request(id): navigationController?.pushViewController(AgentRequestViewController(app: app, itemId: id), animated: true)
        case let .chat(id): openChat(id, app: app)
        }
    }

    func showAgent(_ id: String, animated: Bool) {
        navigationController?.pushViewController(AgentViewController(app: app, agentId: id), animated: animated)
    }

    /// The card of a request in Needs you, by its item's id: there to read
    /// and answer, and saying so once it waits no more.
    func showRequest(_ itemId: String, animated: Bool) {
        navigationController?.pushViewController(AgentRequestViewController(app: app, itemId: itemId), animated: animated)
    }
}

extension UIViewController {
    func openChat(_ chatId: String, app: AppModel) {
        guard mainShell != nil, let nav = navigationController else {
            router?.openSession(chatId)
            return
        }
        guard let session = SessionViewController(app: app, chatId: chatId) else {
            Toast.show("Couldn't open session. Try again.", in: view.window)
            return
        }
        nav.pushViewController(session, animated: true)
    }
}
