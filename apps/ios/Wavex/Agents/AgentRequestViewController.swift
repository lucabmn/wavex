import UIKit

enum RequestReviewText {
    static func deletionNote(verified: Bool) -> String {
        verified ? AgentLabels.deleteRequestNote :
            "Deleting a Cloud agent permanently deletes all files on its Cloud machine."
    }

    static let desktop = "This request needs details from the computer that holds it. Review and approve it in Wavex on that computer."
}

final class AgentRequestViewController: UIViewController, UICollectionViewDelegate {
    private let app: AppModel
    private let itemId: String
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<String, Row>!
    private var workspaceToken: AnyObject?
    private var connectionToken: AnyObject?
    private weak var cardOwner: CoreClient?
    private var requestsToken: AnyObject?
    private var item: NeedsYouItem?
    private var waiting = false
    private var answering: Bool?
    private var result: String?
    private var resultOK = false
    private var unsent = false
    private var push: (notice: RequestNotice, intent: RequestIntent, client: CoreClient)?
    private var review: RequestReview?
    private var verifiedForApproval = false

    struct Row: Hashable {
        enum Kind: Hashable {
            case header
            case line
            case note
            case result(ok: Bool)
            case answer(approve: Bool)
            case chat(String)
            /// A local server's whole command, fixed-width and selectable.
            case command
        }

        let id: String
        var kind: Kind
        var title: String
        var detail: String?
        var busy = false
        var enabled = true
        /// An answer that isn't the one a glance lands on: a yes to what
        /// can't be undone.
        var quiet = false
    }

    init(app: AppModel, itemId: String) {
        self.app = app
        self.itemId = itemId
        super.init(nibName: nil, bundle: nil)
        title = "Request"
        hidesBottomBarWhenPushed = true
    }

    required init?(coder: NSCoder) { fatalError() }

    convenience init(app: AppModel, notice: RequestNotice, intent: RequestIntent, client: CoreClient) {
        self.init(app: app, itemId: notice.itemId)
        push = (notice, intent, client)
        title = "\(intent.title) request?"
        navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .close, primaryAction: UIAction { [weak self] _ in
            self?.dismiss(animated: true)
        })
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        navigationItem.largeTitleDisplayMode = .never
        var config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
        config.backgroundColor = .clear
        collectionView = UICollectionView(frame: view.bounds, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: config))
        collectionView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        collectionView.backgroundColor = .clear
        collectionView.delegate = self
        view.addSubview(collectionView)

        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Row> { cell, _, row in
            var c = UIListContentConfiguration.subtitleCell()
            c.text = row.title
            c.textProperties.font = Fonts.ui(.sansMedium, 16)
            c.textProperties.color = Palette.text
            c.secondaryText = row.detail
            c.textProperties.numberOfLines = 0
            c.secondaryTextProperties.numberOfLines = 0
            c.textProperties.lineBreakMode = .byCharWrapping
            c.secondaryTextProperties.lineBreakMode = .byCharWrapping
            c.secondaryTextProperties.font = Fonts.ui(.sans, 13)
            c.secondaryTextProperties.color = Palette.secondary
            c.textToSecondaryTextVerticalPadding = 3
            var accessories: [UICellAccessory] = []
            switch row.kind {
            case .header:
                c.textProperties.font = Fonts.ui(.sansSemibold, 20)
                c.directionalLayoutMargins.top = 14
                c.directionalLayoutMargins.bottom = 14
            case .line:
                c.textProperties.font = Fonts.ui(.sans, 13)
                c.textProperties.color = Palette.secondary
                c.secondaryTextProperties.font = Fonts.ui(.sans, 16)
                c.secondaryTextProperties.color = Palette.text
            case .note:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.textProperties.color = Palette.secondary
            case let .result(ok):
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.image = UIImage(systemName: ok ? "checkmark.circle" : "exclamationmark.triangle")
                c.imageProperties.tintColor = ok ? Palette.success : Palette.danger
            case let .answer(approve):
                c.textProperties.color = !row.enabled ? Palette.tertiary : row.quiet ? Palette.secondary : approve ? Palette.accent : Palette.danger
                c.image = UIImage(systemName: approve ? "checkmark" : "xmark")
                c.imageProperties.tintColor = c.textProperties.color
                if row.busy {
                    let spinner = UIActivityIndicatorView(style: .medium)
                    spinner.startAnimating()
                    accessories.append(.customView(configuration: .init(customView: spinner, placement: .trailing())))
                }
            case .chat:
                c.image = UIImage(systemName: "bubble.left.and.text.bubble.right")
                c.imageProperties.tintColor = Palette.secondary
                accessories.append(.disclosureIndicator())
            case .command:
                break
            }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.accessibilityIdentifier = "request-\(row.id)"
        }
        let commandCell = UICollectionView.CellRegistration<McpCommandCell, Row> { cell, _, row in
            cell.show(row.detail ?? "")
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessibilityIdentifier = "request-\(row.id)"
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { cv, path, row in
            if case .command = row.kind {
                return cv.dequeueConfiguredReusableCell(using: commandCell, for: path, item: row)
            }
            return cv.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }
        if push != nil {
            collectionView.accessibilityIdentifier = "request-review"
            loadReview()
            return
        }
        cardOwner = app.client
        reload()
        workspaceToken = app.observeWorkspace { [weak self] in self?.reload() }
        connectionToken = app.observe { [weak self] in self?.reload() }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if push == nil, requestsToken == nil { requestsToken = app.watchRequests() }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        requestsToken = nil
    }

    /// Push reviews never subscribe to the workspace cache. Only the exact
    /// object returned by this read can be spent, once, on confirmation.
    private func loadReview() {
        guard let (notice, _, client) = push, client === app.client else { return }
        navigationItem.rightBarButtonItem = nil
        contentUnavailableConfiguration = UIContentUnavailableConfiguration.loading()
        Task { @MainActor [weak self] in
            do {
                // A cold notification can precede the first registry heartbeat.
                // Wait briefly for presence only, never for a cached card.
                for _ in 0..<20 {
                    guard client === self?.app.client else { return }
                    if client.devices().contains(where: { $0.id == notice.deviceId && $0.online }) { break }
                    try await Task.sleep(for: .milliseconds(200))
                }
                guard client === self?.app.client else { return }
                let review = try await client.reviewRequest(kind: notice.kind, deviceId: notice.deviceId, requestId: notice.id)
                guard let self, client === self.app.client else { return }
                let item = review.item()
                guard item.id == itemId, item.request != nil else { return reviewFailed() }
                self.review = review
                verifiedForApproval = review.canApprove()
                self.item = item
                reload()
            } catch {
                guard let self, client === self.app.client else { return }
                reviewFailed()
            }
        }
    }

    private func reviewFailed() {
        review = nil
        item = nil
        answering = nil
        dataSource.apply(NSDiffableDataSourceSnapshot<String, Row>(), animatingDifferences: false)
        var message = UIContentUnavailableConfiguration.empty()
        message.text = "Couldn't verify this request."
        message.secondaryText = "It may have changed, been answered or gone offline. Check again before deciding."
        contentUnavailableConfiguration = message
        navigationItem.rightBarButtonItem = UIBarButtonItem(title: "Check again", primaryAction: UIAction { [weak self] _ in
            self?.loadReview()
        })
    }

    private func reload() {
        if push == nil {
            if cardOwner !== app.client {
                item = nil
                waiting = false
                dataSource.apply(NSDiffableDataSourceSnapshot<String, Row>(), animatingDifferences: false)
                return
            }
            let current = app.needsYou?.items.first { $0.id == itemId && $0.request != nil }
            if let current { item = current }
            waiting = current != nil
        }
        var s = NSDiffableDataSourceSnapshot<String, Row>()
        guard let item, let request = item.request else {
            dataSource.apply(s, animatingDifferences: false)
            var gone = UIContentUnavailableConfiguration.empty()
            gone.image = UIImage(systemName: "checkmark.circle")
            gone.text = "This request is no longer waiting."
            contentUnavailableConfiguration = gone
            return
        }
        contentUnavailableConfiguration = nil

        var facts: [String] = []
        if let agent = item.agentName { facts.append("Asked by \(agent)") }
        if let device = request.deviceName { facts.append("On \(device)") }
        if push != nil { facts.append("Device ID \(request.deviceId)") }
        if let tool = request.tool { facts.append("Tool: \(tool)") }
        if let note = item.note { facts.append(note) }
        s.appendSections(["request"])
        s.appendItems([Row(id: "header", kind: .header, title: AgentLabels.needTitle(item), detail: facts.joined(separator: "\n").nonEmpty)])

        if let detail = request.mcpDetail {
            // All of it, ungated by length: a local server is a program its
            // computer starts, so the person reads the whole command first.
            let facts = McpRequestText.facts(detail, deviceName: request.deviceName ?? request.deviceId)
            s.appendSections(["mcp"])
            s.appendItems(facts.enumerated().map { i, fact in
                Row(id: "mcp:\(i)", kind: .line, title: fact.0, detail: fact.1)
            })
            if let command = detail.commandLine {
                s.appendSections(["command"])
                var rows = [Row(id: "command", kind: .command, title: "Command", detail: command)]
                if McpRequestText.runsCommand(detail) {
                    rows.append(Row(id: "runs", kind: .note, title: McpRequestText.runsNote(deviceName: request.deviceName ?? request.deviceId)))
                }
                s.appendItems(rows)
            }
        }
        if (push != nil || request.mcpDetail == nil) && !request.lines.isEmpty {
            s.appendSections(["lines"])
            s.appendItems(request.lines.enumerated().map { i, line in
                Row(id: "line:\(i)", kind: .line, title: line.field, detail: line.before.map { "\($0) → \(line.value)" } ?? line.value)
            })
        }
        let deletes = request.change == .delete || request.mcpChange == .remove
        let target = push == nil ? request.targetAgentId.flatMap { app.agent($0) } : nil
        if request.change == .delete {
            s.appendSections(["delete"])
            let note = push == nil && target?.place == .cloud ? AgentEdits.cloudDelete
                : RequestReviewText.deletionNote(verified: push == nil || verifiedForApproval)
            s.appendItems([Row(id: "delete-note", kind: .note, title: note)])
        } else if target?.place == .cloud && (request.change == .archive || request.change == .allowIntegration) {
            s.appendSections(["cloud"])
            let note = request.change == .archive ? AgentEdits.cloudArchive : AgentEdits.cloudNote
            s.appendItems([Row(id: "cloud-note", kind: .note, title: note)])
        } else if request.mcpChange == .remove {
            s.appendSections(["delete"])
            s.appendItems([Row(id: "delete-note", kind: .note, title: "Removing this server disconnects it. Agents lose access to its tools.")])
        }
        if let push {
            s.appendSections(["answer"])
            if let result {
                s.appendItems([Row(id: "result", kind: .result(ok: resultOK), title: result)])
            } else if push.intent == .approve, !verifiedForApproval {
                s.appendItems([Row(id: "desktop", kind: .note, title: RequestReviewText.desktop)])
            } else {
                let approve = push.intent == .approve
                let label = deletes && approve ? "Confirm deletion" : push.intent.confirmation
                s.appendItems([Row(id: "confirm", kind: .answer(approve: approve), title: label,
                                   busy: answering != nil, enabled: review != nil, quiet: deletes && approve)])
            }
            dataSource.apply(s, animatingDifferences: false)
            return
        }

        // An answer that never left this phone says nothing about a request
        // someone answered elsewhere in the meantime: that one is just over.
        let answeredElsewhere = !waiting && answering == nil && (result == nil || unsent)
        var answers: [Row] = []
        if let result, !answeredElsewhere {
            answers.append(Row(id: "result", kind: .result(ok: resultOK), title: result))
        } else if waiting, answering == nil, let problem = app.requestProblems[itemId] {
            answers.append(Row(id: "result", kind: .result(ok: false), title: problem))
        } else if answeredElsewhere {
            answers.append(Row(id: "gone", kind: .note, title: "This request is no longer waiting."))
        }
        if waiting || answering != nil {
            let idle = answering == nil
            let approve = Row(id: "approve", kind: .answer(approve: true), title: "Approve", busy: answering == true, enabled: idle && canApprove(request), quiet: deletes)
            let decline = Row(id: "decline", kind: .answer(approve: false), title: "Decline", busy: answering == false, enabled: idle)
            // What can't be undone is not the answer a glance lands on.
            answers.append(contentsOf: deletes ? [decline, approve] : [approve, decline])
        }
        if !answers.isEmpty {
            s.appendSections(["answer"])
            s.appendItems(answers)
        }
        if let chat = item.chatId {
            s.appendSections(["chat"])
            s.appendItems([Row(id: "chat", kind: .chat(chat), title: "Open chat")])
        }
        dataSource.apply(s, animatingDifferences: false)
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool {
        guard let row = dataSource.itemIdentifier(for: path) else { return false }
        switch row.kind {
        case .answer: return row.enabled
        case .chat: return true
        case .header, .line, .note, .result, .command: return false
        }
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.kind {
        case let .answer(approve): answer(approve)
        case let .chat(chat): openChat(chat, app: app)
        case .header, .line, .note, .result, .command: break
        }
    }

    private func canApprove(_ request: RequestView) -> Bool {
        guard request.change == .delete || request.change == .archive || request.change == .allowIntegration else { return true }
        guard let id = request.targetAgentId, let agent = app.agent(id) else { return false }
        if request.change == .allowIntegration { return agent.place == .host }
        guard AgentEdits.canApproveDeletion(agent.place) else { return false }
        return agent.place != .cloud || (request.deviceId == agent.homeDeviceId && app.cloudHomeReady(agent.homeDeviceId))
    }

    private func answer(_ approve: Bool) {
        guard let item, answering == nil else { return }
        if let (_, intent, client) = push {
            guard client === app.client, let review, approve == (intent == .approve), !approve || review.canApprove(),
                  view.window?.windowScene?.activationState == .foregroundActive else { return }
            self.review = nil
            answering = approve
            reload()
            Task { @MainActor [weak self] in
                guard let self, client === self.app.client else { return }
                do {
                    let outcome = try await client.confirmRequest(review: review, approve: approve)
                    guard client === app.client else { return }
                    result = AgentLabels.outcome(outcome)
                    resultOK = outcome.status == .approved || outcome.status == .declined
                    answering = nil
                    reload()
                } catch {
                    if client === app.client { reviewFailed() }
                }
            }
            return
        }
        guard let owner = cardOwner, owner === app.client, !approve || item.request.map(canApprove) == true else { return }
        answering = approve
        result = nil
        unsent = false
        reload()
        Task { @MainActor in
            guard owner === app.client, !approve || item.request.map(canApprove) == true else { answering = nil; reload(); return }
            do {
                let outcome = try await self.app.answerRequest(item, approve: approve)
                guard owner === app.client else { return }
                self.result = AgentLabels.outcome(outcome)
                self.resultOK = outcome.status == .approved || outcome.status == .declined
            } catch {
                guard owner === app.client else { return }
                NSLog("answer request failed: \(error)")
                // A device that can't take the answer from here says where it
                // can be given, in a sentence of its own.
                self.result = error is AgentsError ? AgentEdits.problem(error) : "Couldn't send your answer: \(CloudStore.message(error))"
                self.resultOK = false
                self.unsent = true
                self.app.refreshRequests(force: true)
            }
            self.answering = nil
            self.reload()
        }
    }
}
