import UIKit

final class AgentViewController: UIViewController, UICollectionViewDelegate, UITextFieldDelegate {
    private let app: AppModel
    private let agentId: String
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Section, Row>!
    private var workspaceToken: AnyObject?
    private var connectionToken: AnyObject?
    private let cloud = PrivateCloudMachines()
    private var changing = false
    private var voiceToken: AnyObject?
    private var shownLine: String?
    private let bar = Glass.surface()
    private let field = UITextField()
    private lazy var sendButton: UIButton = {
        var c = UIButton.Configuration.filled()
        c.image = UIImage(systemName: "arrow.up", withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .semibold))
        c.baseBackgroundColor = Palette.text
        c.baseForegroundColor = Palette.background
        c.cornerStyle = .capsule
        let button = UIButton(configuration: c, primaryAction: UIAction { [weak self] _ in self?.send() })
        button.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            button.widthAnchor.constraint(equalToConstant: 36),
            button.heightAnchor.constraint(equalToConstant: 36),
        ])
        return button
    }()

    struct Section: Hashable {
        let id: String
        let title: String?
    }

    struct Row: Hashable {
        enum Kind: Hashable {
            case header
            case mainChat(String)
            case call
            case note
            case newTask
            case cloudAction
            case task(String)
        }

        let id: String
        var kind: Kind
        var title: String
        var detail: String?
        var time: String?
        var agent: AgentView?
        var indicator: ChatIndicator?
    }

    init(app: AppModel, agentId: String) {
        self.app = app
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
        collectionView.keyboardDismissMode = .interactive
        collectionView.contentInset.bottom = 76
        collectionView.verticalScrollIndicatorInsets.bottom = 76
        view.addSubview(collectionView)

        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Row> { cell, _, row in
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
                    let summary = NSMutableAttributedString(attributedString: AgentLabels.summary(agent))
                    if let detail = row.detail {
                        summary.append(NSAttributedString(string: "\n" + detail, attributes: [.font: Fonts.ui(.sans, 13), .foregroundColor: Palette.secondary]))
                    }
                    c.secondaryAttributedText = summary
                    let avatar = AgentAvatarView(agent: agent, side: 56)
                    accessories.append(.customView(configuration: .init(customView: avatar, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(56))))
                    if agent.chief {
                        accessories.append(.label(text: "Chief", options: .init(tintColor: Palette.secondary, font: Fonts.ui(.sansMedium, 13))))
                    }
                }
            case .mainChat:
                c.image = UIImage(systemName: "bubble.left.and.text.bubble.right")
                c.imageProperties.tintColor = Palette.secondary
                accessories.append(.disclosureIndicator())
            case .call:
                c.image = UIImage(systemName: "phone")
                c.imageProperties.tintColor = Palette.accent
            case .cloudAction:
                c.image = UIImage(systemName: "cloud")
                c.textProperties.color = Palette.accent
            case .newTask:
                c.image = UIImage(systemName: "square.and.pencil")
                c.imageProperties.tintColor = Palette.accent
            case .note:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.textProperties.color = Palette.secondary
            case .task:
                let glyph = StatusGlyph(Self.glyph(row.indicator ?? .idle))
                glyph.frame = CGRect(x: 0, y: 0, width: 12, height: 12)
                accessories.append(.customView(configuration: .init(customView: glyph, placement: .leading(displayed: .always), reservedLayoutWidth: .custom(16))))
                if let time = row.time {
                    accessories.append(.label(text: time, options: .init(tintColor: Palette.tertiary, font: Fonts.ui(.sans, 13))))
                }
                accessories.append(.disclosureIndicator())
            }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.accessibilityIdentifier = "agent-\(row.id)"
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
        buildBar()
        reload()
        workspaceToken = app.observeWorkspace { [weak self] in self?.reload() }
        connectionToken = app.observe { [weak self] in self?.reload() }
        // A call reports many times a second; the page only cares who is on it.
        voiceToken = app.voice.observe { [weak self] in
            guard let self, self.lineShown() != self.shownLine else { return }
            self.reload()
        }
    }

    private func lineShown() -> String {
        let voice = app.voice
        return "\(voice.live)|\(voice.callee?.id ?? "")"
    }

    private static func glyph(_ indicator: ChatIndicator) -> StatusGlyph.Kind {
        switch indicator {
        case .working, .waiting: .spinner
        case .awaitingInput: .dot(StatusTone.input)
        case .errored: .dot(StatusTone.failed)
        case .completed: .check(StatusTone.done)
        case .idle: .dot(StatusTone.idle)
        }
    }

    private func buildBar() {
        bar.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(bar)
        field.font = Fonts.ui(.sans, 16)
        field.textColor = Palette.text
        field.returnKeyType = .send
        field.enablesReturnKeyAutomatically = true
        field.delegate = self
        field.accessibilityIdentifier = "agent-message"
        field.addAction(UIAction { [weak self] _ in self?.syncSend() }, for: .editingChanged)
        sendButton.accessibilityLabel = "Send"
        sendButton.accessibilityIdentifier = "agent-send"
        let row = UIStackView(arrangedSubviews: [field, sendButton])
        row.alignment = .center
        row.spacing = 8
        row.translatesAutoresizingMaskIntoConstraints = false
        bar.contentView.addSubview(row)
        NSLayoutConstraint.activate([
            bar.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 16),
            bar.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -16),
            bar.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -8),
            row.topAnchor.constraint(equalTo: bar.contentView.topAnchor, constant: 6),
            row.bottomAnchor.constraint(equalTo: bar.contentView.bottomAnchor, constant: -6),
            row.leadingAnchor.constraint(equalTo: bar.contentView.leadingAnchor, constant: 18),
            row.trailingAnchor.constraint(equalTo: bar.contentView.trailingAnchor, constant: -6),
        ])
    }

    private func syncSend() {
        let agent = app.agent(agentId)
        let writable = agent != nil && agent?.archived == false && agent?.mainChatId != nil
        field.isEnabled = writable
        sendButton.isEnabled = writable && !(field.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func reload() {
        var s = NSDiffableDataSourceSnapshot<Section, Row>()
        cloud.update([app.agent(agentId)].compactMap { $0 }, app: app) { [weak self] in self?.reload() }
        guard let agent = app.agent(agentId) else {
            title = "Agent"
            navigationItem.rightBarButtonItems = nil
            bar.isHidden = true
            dataSource.apply(s, animatingDifferences: false)
            var gone = UIContentUnavailableConfiguration.empty()
            gone.image = UIImage(systemName: "person.crop.circle.badge.xmark")
            gone.text = "This agent is gone."
            contentUnavailableConfiguration = gone
            return
        }
        contentUnavailableConfiguration = nil
        bar.isHidden = false
        title = agent.name
        syncBarItems(agent)
        field.placeholder = "Message \(agent.name)"

        var facts: [String] = []
        if agent.archived { facts.append("Archived") }
        if agent.openTasks > 0 { facts.append(agent.openTasks == 1 ? "1 open task" : "\(agent.openTasks) open tasks") }
        if let until = agent.asleepUntilMs {
            let time = Date(timeIntervalSince1970: TimeInterval(until) / 1000).formatted(date: .omitted, time: .shortened)
            facts.append("Asleep until \(time)")
        }
        let top = Section(id: "agent", title: nil)
        s.appendSections([top])
        s.appendItems([Row(id: "header", kind: .header, title: agent.name, detail: facts.joined(separator: " · ").nonEmpty, agent: agent)], toSection: top)
        if agent.place == .cloud {
            s.appendItems([Row(id: "cloud", kind: .note, title: cloud.description(agent), detail: AgentEdits.cloudNote)], toSection: top)
            if !changing, let action = cloud.action(agent.id) {
                s.appendItems([Row(id: "cloud-action", kind: .cloudAction, title: action)], toSection: top)
            }
        }
        if let chat = agent.mainChatId {
            s.appendItems([Row(id: "main", kind: .mainChat(chat), title: "Open main chat")], toSection: top)
        } else {
            s.appendItems([Row(id: "no-main", kind: .note, title: "Its home device hasn't created the main chat yet.")], toSection: top)
        }
        shownLine = lineShown()
        if !agent.archived && (agent.place != .cloud || !agent.runDeviceId.isEmpty) {
            let voice = app.voice
            switch voice.line(for: agent) {
            case .host, .choose:
                if voice.live, voice.callee?.id == agent.id {
                    s.appendItems([Row(id: "call", kind: .call, title: "On a call", detail: "Open the call")], toSection: top)
                } else {
                    let other = voice.live ? "Ends your call with \(voice.calleeName)" : nil
                    s.appendItems([Row(id: "call", kind: .call, title: "Call", detail: other)], toSection: top)
                }
            case let .blocked(why):
                s.appendItems([Row(id: "no-call", kind: .note, title: why)], toSection: top)
            }
            s.appendItems([Row(id: "new-task", kind: .newTask, title: "New task")], toSection: top)
        }

        let now = Int64(Date().timeIntervalSince1970 * 1000)
        var seen = Set<String>()
        var any = false
        for lane in AgentLabels.lanes {
            let rows = AgentEdits.boardLane(agent.tasks, lane: lane).filter { seen.insert($0.chatId).inserted }.map { task in
                Row(
                    id: "task:\(task.chatId)",
                    kind: .task(task.chatId),
                    title: task.title,
                    detail: task.needs ?? task.assignedByAgentName.map { "From \($0)" },
                    time: relativeTimeLabel(atMs: task.lastActivityMs, nowMs: now),
                    indicator: task.indicator
                )
            }
            guard !rows.isEmpty else { continue }
            let label = AgentLabels.lane(lane)
            let section = Section(id: "lane:\(lane)", title: any ? label : "\(AgentEdits.boardTitle) · \(label)")
            any = true
            s.appendSections([section])
            s.appendItems(rows, toSection: section)
        }
        if !any {
            let section = Section(id: "tasks", title: AgentEdits.boardTitle)
            s.appendSections([section])
            s.appendItems([Row(id: "no-tasks", kind: .note, title: "No tasks yet")], toSection: section)
        }
        dataSource.apply(s, animatingDifferences: false)
        syncSend()
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool {
        guard let row = dataSource.itemIdentifier(for: path) else { return false }
        switch row.kind {
        case .mainChat, .task, .call, .newTask, .cloudAction: return true
        case .header, .note: return false
        }
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.kind {
        case let .mainChat(chat), let .task(chat): openChat(chat, app: app)
        case .call:
            guard let agent = app.agent(agentId) else { return }
            view.endEditing(true)
            openVoice(app: app, source: nil, agent: agent)
        case .newTask: newTask()
        case .cloudAction:
            guard !changing, let agent = app.agent(agentId) else { return }
            cloud.request(agent, app: app, host: self) { [weak self] in self?.reload() }
        case .header, .note: break
        }
    }

    /// A task's menu: the lanes of the board to move it to, at the end.
    func collectionView(_ collectionView: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
        guard let path = indexPaths.first, let row = dataSource.itemIdentifier(for: path), case let .task(chat) = row.kind,
              let task = app.agent(agentId)?.tasks.first(where: { $0.chatId == chat })
        else { return nil }
        return UIContextMenuConfiguration(identifier: chat as NSString, previewProvider: nil) { [weak self] _ in
            let lanes = AgentLabels.lanes.map { lane in
                UIAction(title: AgentLabels.lane(lane), attributes: lane == task.lane ? .disabled : [], state: lane == task.lane ? .on : .off) { _ in
                    self?.move(chat, to: lane)
                }
            }
            return UIMenu(children: [UIMenu(title: "Move to", image: UIImage(systemName: "arrow.right.square"), children: lanes)])
        }
    }

    // MARK: Changing the agent

    /// What the bar's items were last made for. They are made anew only
    /// when that changes, so that a menu the person has open stays open
    /// through the workspace's refreshes.
    private var barMadeFor: [String?]?

    private func syncBarItems(_ agent: AgentView) {
        if agent.place == .cloud && (changing || cloud.busy || !app.cloudHomeReady(agent.homeDeviceId)) {
            navigationItem.rightBarButtonItems = nil
            barMadeFor = nil
            return
        }
        let madeFor: [String?] = [
            agent.archived ? "archived" : nil, agent.mainChatId,
            agent.sandbox?.deviceId, agent.sandbox?.keeperDeviceId, agent.sandbox?.keeperDeviceName,
        ]
        guard madeFor != barMadeFor else { return }
        barMadeFor = madeFor
        let edit = UIBarButtonItem(title: "Edit", primaryAction: UIAction { [weak self] _ in self?.edit() })
        edit.accessibilityIdentifier = "agent-edit-open"
        let away = agent.archived
            ? UIAction(title: "Bring back", image: UIImage(systemName: "arrow.uturn.backward")) { [weak self] _ in self?.setArchived(false) }
            : UIAction(title: "Archive", image: UIImage(systemName: "archivebox")) { [weak self] _ in self?.confirmArchive() }
        let delete = UIAction(title: "Delete", image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in self?.confirmDelete() }
        var items: [UIMenuElement] = []
        // A sandbox agent's machine: started, stopped or made anew by the
        // computer that keeps it, as it stands when the menu opens.
        if let sandbox = agent.sandbox, let machine = sandbox.deviceId, !agent.archived {
            let keeperName = sandbox.keeperDeviceName ?? sandbox.keeperDeviceId
            items.append(UIMenu(title: "Sandbox on \(keeperName)", options: .displayInline, children: [
                DeviceActions.sandboxMenu(app: app, keeper: sandbox.keeperDeviceId, keeperName: keeperName, sandbox: machine, host: self) {},
            ]))
        }
        // The person's own agent carries on in a new main chat; the old one
        // stays, archived, to read.
        if !agent.archived, agent.mainChatId != nil {
            let renew = UIAction(title: AgentEdits.continueMenu, image: UIImage(systemName: "arrow.triangle.2.circlepath")) { [weak self] _ in
                self?.confirmContinue()
            }
            items.append(renew)
        }
        items += [away, delete]
        let menu = UIBarButtonItem(image: UIImage(systemName: "ellipsis.circle"), menu: UIMenu(children: items))
        menu.accessibilityIdentifier = "agent-menu"
        menu.accessibilityLabel = "More"
        navigationItem.rightBarButtonItems = [menu, edit]
    }

    private func edit() {
        guard let agent = app.agent(agentId) else { return }
        let editor = AgentEditorViewController(app: app, agent: agent) { _ in }
        present(MainTabController.nav(editor), animated: true)
    }

    private func confirmArchive() {
        guard let agent = app.agent(agentId) else { return }
        let alert = UIAlertController(title: AgentEdits.archiveTitle(agent), message: AgentEdits.archiveBody(agent), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        let owner = app.client
        alert.addAction(UIAlertAction(title: "Archive", style: .default) { [weak self] _ in
            guard let self, owner === app.client, let current = app.agent(agentId),
                  agent.place == current.place, agent.homeDeviceId == current.homeDeviceId,
                  agent.runDeviceId == current.runDeviceId else { return }
            setArchived(true)
        })
        present(alert, animated: true)
    }

    private func setArchived(_ archived: Bool) {
        if let agent = app.agent(agentId), agent.place == .cloud {
            changeCloud(agent, archived: archived)
            return
        }
        do {
            try app.setAgentArchived(agentId, archived)
        } catch {
            NSLog("archive agent failed: \(error)")
            let what = archived ? "Couldn't archive the agent" : "Couldn't bring the agent back"
            Toast.show("\(what): \(AgentEdits.problem(error))", in: view.window, above: bar)
        }
    }

    private func confirmContinue() {
        guard let agent = app.agent(agentId) else { return }
        let alert = UIAlertController(title: AgentEdits.continueTitle(agent), message: AgentEdits.continueBody(agent), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: AgentEdits.continueAction, style: .default) { [weak self] _ in self?.continueMainChat() })
        present(alert, animated: true)
    }

    /// Asks the agent's home device; it opens the new main chat once done
    /// and says in its own words why not when it refuses.
    private func continueMainChat() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let chat = try await self.app.archiveAndContinueMainChat(self.agentId)
                self.openChat(chat, app: self.app)
            } catch {
                NSLog("archive and continue failed: \(error)")
                let alert = UIAlertController(title: "Couldn't start a new main chat", message: AgentEdits.continueProblem(error), preferredStyle: .alert)
                alert.addAction(UIAlertAction(title: "OK", style: .default))
                self.present(alert, animated: true)
            }
        }
    }

    private func changeCloud(_ agent: AgentView, archived: Bool?) {
        guard !changing, let owner = app.client, app.sameCloudAgent(agent, client: owner) else { return }
        changing = true
        reload()
        Task { @MainActor [weak self] in
            guard let self else { return }
            defer { changing = false; reload() }
            guard app.sameCloudAgent(agent, client: owner) else { return }
            do {
                if let archived {
                    try await owner.setCloudAgentArchived(home: agent.homeDeviceId, agentId: agent.id, archived: archived)
                } else {
                    try await owner.deleteCloudAgent(home: agent.homeDeviceId, agentId: agent.id)
                    if owner === app.client && navigationController?.topViewController === self {
                        navigationController?.popViewController(animated: true)
                    }
                }
            } catch {
                if owner === app.client { Toast.show(AgentEdits.problem(error), in: view.window, above: bar) }
            }
        }
    }

    private func confirmDelete() {
        guard let agent = app.agent(agentId) else { return }
        let owner = app.client
        let alert = UIAlertController(title: AgentEdits.deleteTitle(agent), message: AgentEdits.deleteBody(agent), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Delete agent", style: .destructive) { [weak self] _ in
            guard let self, owner === app.client, let current = app.agent(agentId),
                  current.place == agent.place, current.homeDeviceId == agent.homeDeviceId,
                  current.runDeviceId == agent.runDeviceId else { return }
            if agent.place == .cloud {
                changeCloud(agent, archived: nil)
                return
            }
            do {
                try self.app.deleteAgent(self.agentId)
                self.navigationController?.popViewController(animated: true)
            } catch {
                NSLog("delete agent failed: \(error)")
                Toast.show("Couldn't delete the agent: \(AgentEdits.problem(error))", in: self.view.window, above: self.bar)
            }
        })
        present(alert, animated: true)
    }

    /// A task is a chat of the agent's own, which opens for the person to
    /// write it in.
    private func newTask() {
        guard let agent = app.agent(agentId) else { return }
        view.endEditing(true)
        let alert = UIAlertController(title: "New task for \(agent.name)", message: "The task opens as a chat of its own. Write what you want done there.", preferredStyle: .alert)
        alert.addTextField { field in
            field.placeholder = "A short title"
            field.autocapitalizationType = .sentences
            field.accessibilityIdentifier = "agent-task-title"
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Create task", style: .default) { [weak self, weak alert] _ in
            guard let self else { return }
            let title = alert?.textFields?.first?.text?.trimmingCharacters(in: .whitespacesAndNewlines)
            do {
                let chat = try self.app.createAgentTask(self.agentId, title: title?.nonEmpty)
                self.openChat(chat, app: self.app)
            } catch {
                NSLog("create task failed: \(error)")
                Toast.show("Couldn't create the task: \(AgentEdits.problem(error))", in: self.view.window, above: self.bar)
            }
        })
        present(alert, animated: true)
    }

    private func move(_ chatId: String, to lane: TaskLane) {
        do {
            try app.moveTask(chatId, to: lane)
        } catch {
            NSLog("move task failed: \(error)")
            Toast.show("Couldn't move the task: \(AgentEdits.problem(error))", in: view.window, above: bar)
        }
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        send()
        return false
    }

    private func send() {
        let text = (field.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, let agent = app.agent(agentId) else { return }
        do {
            try app.messageAgent(agentId, text: text)
            field.text = ""
            syncSend()
            Toast.show("Sent to \(agent.name)", in: view.window, above: bar)
        } catch {
            NSLog("message agent failed: \(error)")
            let text: String
            if case CoreError.NotFound = error {
                text = "\(agent.name) has no main chat yet."
            } else if case CoreError.InvalidArgument = error {
                text = "\(agent.name) is archived."
            } else {
                text = "Couldn't send. Try again."
            }
            Toast.show(text, in: view.window, above: bar)
        }
    }
}
