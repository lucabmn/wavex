import UIKit

/// One of a team's agents, as a member of the team may know it: who it is,
/// the member's own chats with it, and whether it may read the member's
/// connected accounts. Nothing here edits the agent, runs it or calls it;
/// that stays with the team's admins on the desktop.
final class TeamAgentViewController: UIViewController, UICollectionViewDelegate {
    private let app: AppModel
    private let orgId: String
    private let agentId: String
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Section, Row>!
    private var teamToken: AnyObject?
    private var starting = false
    /// What the switch was moved to while the team is still being asked.
    private var consentAsked: Bool?

    struct Section: Hashable {
        let id: String
        let title: String?
    }

    struct Row: Hashable {
        enum Kind: Hashable {
            case header
            case start
            case note
            case chat(String)
            case consent
            case apps
            /// Apps the agent was given since the member's yes, with a button
            /// to let it read them too.
            case newApps
        }

        let id: String
        var kind: Kind
        var title: String
        var detail: String?
        var time: String?
        var agent: TeamAgentView?
        var indicator: ChatIndicator?
        var child = false
        var unseen = false
        var on = false
        var busy = false
        /// The apps the row shows: what a yes from it is for, and no other.
        var apps: [String] = []
    }

    init(app: AppModel, orgId: String, agentId: String) {
        self.app = app
        self.orgId = orgId
        self.agentId = agentId
        super.init(nibName: nil, bundle: nil)
        hidesBottomBarWhenPushed = true
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        navigationItem.largeTitleDisplayMode = .never
        var config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
        config.backgroundColor = .clear
        config.headerMode = .supplementary
        collectionView = UICollectionView(frame: view.bounds, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: config))
        collectionView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        collectionView.backgroundColor = .clear
        collectionView.delegate = self
        collectionView.accessibilityIdentifier = "team-agent-list"
        collectionView.refreshControl = UIRefreshControl(frame: .zero, primaryAction: UIAction { [weak self] _ in self?.pulled() })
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
            case .header:
                c.textProperties.font = Fonts.ui(.sansSemibold, 20)
                c.directionalLayoutMargins.top = 14
                c.directionalLayoutMargins.bottom = 14
                if let agent = row.agent {
                    let summary = NSMutableAttributedString(attributedString: TeamLabels.summary(agent))
                    if let detail = row.detail {
                        summary.append(NSAttributedString(string: "\n" + detail, attributes: [.font: Fonts.ui(.sans, 13), .foregroundColor: Palette.secondary]))
                    }
                    c.secondaryAttributedText = summary
                    let avatar = AgentAvatarView(team: agent, side: 56)
                    accessories.append(.customView(configuration: .init(customView: avatar, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(56))))
                }
            case .start:
                c.image = UIImage(systemName: "square.and.pencil")
                c.imageProperties.tintColor = row.busy ? Palette.tertiary : Palette.accent
                if row.busy {
                    c.textProperties.color = Palette.secondary
                    let spinner = UIActivityIndicatorView(style: .medium)
                    spinner.startAnimating()
                    accessories.append(.customView(configuration: .init(customView: spinner, placement: .trailing())))
                }
            case .note:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.textProperties.color = Palette.secondary
            case .chat:
                if row.unseen { c.textProperties.font = Fonts.ui(.sansSemibold, 16) }
                c.secondaryTextProperties.numberOfLines = 2
                let glyph = StatusGlyph(TeamLabels.glyph(row.indicator ?? .idle))
                glyph.frame = CGRect(x: 0, y: 0, width: 12, height: 12)
                accessories.append(.customView(configuration: .init(customView: glyph, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(16))))
                if let time = row.time {
                    accessories.append(.label(text: time, options: .init(tintColor: Palette.tertiary, font: Fonts.ui(.sans, 13))))
                }
                accessories.append(.disclosureIndicator())
            case .consent:
                c.secondaryTextProperties.numberOfLines = 0
                let toggle = UISwitch()
                toggle.isOn = row.on
                toggle.isEnabled = !row.busy
                toggle.onTintColor = Palette.accent
                toggle.accessibilityIdentifier = "team-agent-consent-toggle"
                let shown = row.apps
                toggle.addAction(UIAction { [weak self, weak toggle] _ in
                    self?.consent(toggle?.isOn ?? false, apps: shown)
                }, for: .valueChanged)
                accessories.append(.customView(configuration: .init(customView: toggle, placement: .trailing())))
            case .apps:
                c.secondaryTextProperties.numberOfLines = 0
            case .newApps:
                c.secondaryTextProperties.numberOfLines = 0
                var button = UIButton.Configuration.tinted()
                button.title = "Allow"
                button.cornerStyle = .capsule
                button.baseForegroundColor = Palette.accent
                button.baseBackgroundColor = Palette.accent
                let allow = UIButton(configuration: button)
                allow.isEnabled = !row.busy
                allow.accessibilityIdentifier = "team-agent-allow-apps"
                let shown = row.apps
                allow.addAction(UIAction { [weak self] _ in self?.allow(shown) }, for: .touchUpInside)
                allow.sizeToFit()
                accessories.append(.customView(configuration: .init(customView: allow, placement: .trailing())))
            }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.indentationLevel = row.child ? 1 : 0
            cell.accessibilityIdentifier = "team-agent-\(row.id)"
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
        teamToken = app.observeTeams { [weak self] in self?.reload() }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        app.askTeams()
        if dataSource != nil { reload() }
    }

    private func pulled() {
        app.askTeams()
        // The team answers through its listener; the pull only asks.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in
            self?.collectionView.refreshControl?.endRefreshing()
        }
    }

    private func gone(_ text: String, symbol: String) {
        title = "Agent"
        dataSource.apply(NSDiffableDataSourceSnapshot<Section, Row>(), animatingDifferences: false)
        var gone = UIContentUnavailableConfiguration.empty()
        gone.image = UIImage(systemName: symbol)
        gone.text = text
        contentUnavailableConfiguration = gone
    }

    /// One chat among `listed`. One put away by itself, without its thread
    /// beside it, says where it came from instead of sitting under it.
    private func chatRow(_ chat: TeamChatView, agent: TeamAgentView, in listed: [TeamChatView]) -> Row {
        let loose = TeamLabels.isLoose(chat, in: listed)
        return Row(
            id: "chat:\(chat.id)",
            kind: .chat(chat.id),
            title: TeamLabels.chatTitle(chat),
            detail: loose ? TeamLabels.looseChatDetail(chat, agent: agent) : TeamLabels.chatDetail(chat, agent: agent),
            time: chat.timeLabel.nonEmpty,
            indicator: chat.indicator,
            child: TeamLabels.isStarted(chat) && !loose,
            unseen: chat.unseen
        )
    }

    private func reload() {
        guard let team = app.team(orgId) else {
            gone("This team is no longer here.", symbol: "person.2.slash")
            return
        }
        if case let .closedOut(reason) = team.access {
            gone(TeamLabels.closedOut(reason), symbol: "lock")
            return
        }
        guard let agent = team.agents.first(where: { $0.id == agentId }) else {
            gone("This agent is no longer shared with you.", symbol: "person.crop.circle.badge.xmark")
            return
        }
        contentUnavailableConfiguration = nil
        title = agent.name

        var s = NSDiffableDataSourceSnapshot<Section, Row>()
        let top = Section(id: "agent", title: nil)
        s.appendSections([top])
        let facts = [TeamLabels.name(team), team.synced ? nil : TeamLabels.unsynced].compactMap { $0 }
        s.appendItems([Row(id: "header", kind: .header, title: agent.name, detail: facts.joined(separator: " · "), agent: agent)], toSection: top)
        if agent.canChat {
            s.appendItems([Row(id: "start", kind: .start, title: starting ? "Starting a chat…" : "Start a chat", busy: starting)], toSection: top)
        } else {
            s.appendItems([Row(id: "no-chat", kind: .note, title: TeamLabels.noChat(agent))], toSection: top)
        }

        // An agent that was archived or has no device keeps its chats, to read.
        if agent.canChat || !agent.chats.isEmpty {
            // A thread is the member's own chat and, under it, the chats the
            // agent started from it. It is put away as one; a started chat
            // put away by itself while its thread is in use is archived on
            // its own, after the threads.
            var away = Set<String>()
            for chat in agent.chats where chat.id == chat.threadId && chat.archived { away.insert(chat.threadId) }
            let open = agent.chats.filter { !away.contains($0.threadId) && !$0.archived }
            let archived = agent.chats.filter { away.contains($0.threadId) } + agent.chats.filter { !away.contains($0.threadId) && $0.archived }
            let chats = Section(id: "chats", title: "Your chats")
            s.appendSections([chats])
            if open.isEmpty {
                s.appendItems([Row(id: "no-chats", kind: .note, title: "No chats yet")], toSection: chats)
            } else {
                s.appendItems(open.map { chatRow($0, agent: agent, in: open) }, toSection: chats)
            }
            if !archived.isEmpty {
                let section = Section(id: "archived", title: "Archived")
                s.appendSections([section])
                s.appendItems(archived.map { chatRow($0, agent: agent, in: archived) }, toSection: section)
            }
        }

        // The apps it may read are told to everyone the agent is shown to;
        // the yes is asked only of a member who may use it.
        let accounts = Section(id: "accounts", title: "Connected accounts")
        s.appendSections([accounts])
        if TeamLabels.mayConsent(agent) {
            // On, the switch names the apps the yes is for; off, the apps a
            // yes would be for, and the first yes is for exactly those.
            let shown = agent.consented ? agent.consentedApps : TeamLabels.appsToAsk(agent)
            s.appendItems([
                Row(
                    id: "consent",
                    kind: .consent,
                    title: "May read my connected accounts",
                    detail: TeamLabels.appList(shown),
                    on: consentAsked ?? agent.consented,
                    busy: consentAsked != nil,
                    apps: shown
                ),
            ], toSection: accounts)
            if agent.consented, !agent.unconsentedApps.isEmpty {
                s.appendItems([
                    Row(
                        id: "apps-new",
                        kind: .newApps,
                        title: TeamLabels.newSince,
                        detail: TeamLabels.appList(agent.unconsentedApps),
                        busy: consentAsked != nil,
                        apps: agent.unconsentedApps
                    ),
                ], toSection: accounts)
            }
            s.appendItems([Row(id: "consent-note", kind: .note, title: TeamLabels.consentNote(agent))], toSection: accounts)
        } else {
            s.appendItems([
                Row(id: "apps", kind: .apps, title: "Apps it may read", detail: TeamLabels.appList(agent.integrations)),
            ], toSection: accounts)
        }
        dataSource.apply(s, animatingDifferences: false)
    }

    // MARK: Asking the team

    private func start() {
        guard !starting else { return }
        starting = true
        reload()
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let chat = try await self.app.startTeamChat(orgId: self.orgId, agentId: self.agentId)
                self.starting = false
                self.reload()
                self.openChat(chat, app: self.app)
            } catch {
                self.starting = false
                self.reload()
                self.showTeamProblem(error)
            }
        }
    }

    /// A yes is for the apps the switch showed and no other; a no takes all
    /// of it back.
    private func consent(_ on: Bool, apps: [String]) {
        guard consentAsked == nil else { return }
        consentAsked = on
        reload()
        Task { @MainActor [weak self] in
            guard let self else { return }
            var failure: Error?
            do {
                if on {
                    try await self.app.consentToTeamApps(orgId: self.orgId, agentId: self.agentId, apps: apps)
                } else {
                    try await self.app.setTeamConsent(orgId: self.orgId, agentId: self.agentId, consent: false)
                }
            } catch {
                failure = error
            }
            // The switch goes back to what the team has, done or not.
            self.consentAsked = nil
            self.reload()
            if let failure { self.showTeamProblem(failure) }
        }
    }

    /// Lets the agent read the apps it was given since the member's yes:
    /// those the row showed, no other.
    private func allow(_ apps: [String]) {
        guard consentAsked == nil, !apps.isEmpty else { return }
        consentAsked = true
        reload()
        Task { @MainActor [weak self] in
            guard let self else { return }
            var failure: Error?
            do {
                try await self.app.consentToTeamApps(orgId: self.orgId, agentId: self.agentId, apps: apps)
            } catch {
                failure = error
            }
            self.consentAsked = nil
            self.reload()
            if let failure { self.showTeamProblem(failure) }
        }
    }

    private func rename(_ chat: TeamChatView) {
        let alert = UIAlertController(title: "Rename Chat", message: nil, preferredStyle: .alert)
        alert.addTextField { $0.text = chat.hasTitle ? chat.title : nil }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Rename", style: .default) { [weak self, weak alert] _ in
            let title = alert?.textFields?.first?.text?.trimmingCharacters(in: .whitespaces) ?? ""
            guard let self, !title.isEmpty else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    try await self.app.renameTeamChat(orgId: self.orgId, chatId: chat.id, title: title)
                } catch {
                    self.showTeamProblem(error)
                }
            }
        })
        present(alert, animated: true)
    }

    private func archive(_ chat: TeamChatView, _ archived: Bool) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                try await self.app.archiveTeamChat(orgId: self.orgId, chatId: chat.id, archived: archived)
            } catch {
                self.showTeamProblem(error)
            }
        }
    }

    private func confirmDelete(_ chat: TeamChatView) {
        let message = "\u{201C}\(TeamLabels.chatTitle(chat))\u{201D} will be permanently deleted. This can\u{2019}t be undone."
        let alert = UIAlertController(title: "Delete chat?", message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Delete", style: .destructive) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    try await self.app.deleteTeamChat(orgId: self.orgId, chatId: chat.id)
                } catch {
                    self.showTeamProblem(error)
                }
            }
        })
        present(alert, animated: true)
    }

    /// A chat whose agent the member may not use isn't opened: the team
    /// gives none of it to read. It says why, and what can still be done.
    private func showClosed(_ chat: TeamChatView, at path: IndexPath) {
        let agent = app.teamAgent(orgId, agentId)?.name ?? "this agent"
        let sheet = UIAlertController(title: TeamLabels.chatTitle(chat), message: TeamLabels.noRight(agent: agent), preferredStyle: .actionSheet)
        sheet.addAction(UIAlertAction(title: chat.archived ? "Unarchive" : "Archive", style: .default) { [weak self] _ in
            self?.archive(chat, !chat.archived)
        })
        sheet.addAction(UIAlertAction(title: "Delete", style: .destructive) { [weak self] _ in self?.confirmDelete(chat) })
        sheet.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        if let popover = sheet.popoverPresentationController {
            if let cell = collectionView.cellForItem(at: path) {
                popover.sourceView = cell
                popover.sourceRect = cell.bounds
            } else {
                popover.sourceView = view
                popover.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 0, height: 0)
            }
        }
        present(sheet, animated: true)
    }

    // MARK: Collection view

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool {
        guard let row = dataSource.itemIdentifier(for: path) else { return false }
        switch row.kind {
        case .chat: return true
        case .start: return !row.busy
        case .header, .note, .consent, .apps, .newApps: return false
        }
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.kind {
        case let .chat(id):
            if let chat = app.teamAgent(orgId, agentId)?.chats.first(where: { $0.id == id }), TeamLabels.isClosed(chat) {
                showClosed(chat, at: path)
            } else {
                openChat(id, app: app)
            }
        case .start: start()
        case .header, .note, .consent, .apps, .newApps: break
        }
    }

    /// Only the member's own chats can be renamed or put away. A chat the
    /// agent started is read, nothing more. One whose agent the member may
    /// not use is only archived or deleted.
    func collectionView(_ collectionView: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
        guard let path = indexPaths.first, let row = dataSource.itemIdentifier(for: path), case let .chat(id) = row.kind,
              let chat = app.teamAgent(orgId, agentId)?.chats.first(where: { $0.id == id }),
              !chat.readOnly || TeamLabels.isClosed(chat)
        else { return nil }
        return UIContextMenuConfiguration(identifier: id as NSString, previewProvider: nil) { [weak self] _ in
            guard let self else { return nil }
            if TeamLabels.isClosed(chat) {
                return UIMenu(children: [
                    chat.archived
                        ? UIAction(title: "Unarchive", image: UIImage(systemName: "tray.and.arrow.up")) { _ in self.archive(chat, false) }
                        : UIAction(title: "Archive", image: UIImage(systemName: "archivebox")) { _ in self.archive(chat, true) },
                    UIAction(title: "Delete…", image: UIImage(systemName: "trash"), attributes: .destructive) { _ in self.confirmDelete(chat) },
                ])
            }
            if chat.archived {
                return UIMenu(children: [
                    UIAction(title: "Unarchive", image: UIImage(systemName: "tray.and.arrow.up")) { _ in self.archive(chat, false) },
                    UIAction(title: "Rename…", image: UIImage(systemName: "pencil")) { _ in self.rename(chat) },
                ])
            }
            return UIMenu(children: [
                UIAction(title: "Rename…", image: UIImage(systemName: "pencil")) { _ in self.rename(chat) },
                UIAction(title: "Archive", image: UIImage(systemName: "archivebox")) { _ in self.archive(chat, true) },
            ])
        }
    }
}
