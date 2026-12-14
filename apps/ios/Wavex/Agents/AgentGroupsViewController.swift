import UIKit

/// The person's groups of agents: made, renamed, coloured and deleted here.
/// Which agents are in one is said in each agent's editor.
final class AgentGroupsViewController: UIViewController, UICollectionViewDelegate {
    private let app: AppModel
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<String, Row>!
    private var workspaceToken: AnyObject?

    struct Row: Hashable {
        enum Kind: Hashable {
            case group(String)
            case add
            case note
        }

        let id: String
        var kind: Kind
        var title: String
        var detail: String?
        var hue: String?
    }

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
        title = "Groups"
        hidesBottomBarWhenPushed = true
    }

    required init?(coder: NSCoder) { fatalError() }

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
        collectionView.accessibilityIdentifier = "groups-list"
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
            case let .group(id):
                c.image = UIImage(systemName: "circle.fill")
                c.imageProperties.tintColor = row.hue.map(AgentLabels.hue) ?? Palette.tertiary
                c.imageProperties.reservedLayoutSize = CGSize(width: 20, height: 20)
                c.imageProperties.maximumSize = CGSize(width: 14, height: 14)
                if let self {
                    let more = UIButton(type: .system)
                    more.setImage(UIImage(systemName: "ellipsis.circle"), for: .normal)
                    more.tintColor = Palette.secondary
                    more.menu = self.menu(for: id)
                    more.showsMenuAsPrimaryAction = true
                    more.accessibilityIdentifier = "groups-menu-\(id)"
                    more.accessibilityLabel = "More"
                    accessories.append(.customView(configuration: .init(customView: more, placement: .trailing())))
                }
            case .add:
                c.image = UIImage(systemName: "plus")
                c.imageProperties.tintColor = Palette.accent
                c.textProperties.color = Palette.accent
            case .note:
                c.textProperties.font = Fonts.ui(.sans, 15)
                c.textProperties.color = Palette.secondary
            }
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            cell.accessories = accessories
            cell.accessibilityIdentifier = "groups-\(row.id)"
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { cv, path, row in
            cv.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }
        reload()
        workspaceToken = app.observeWorkspace { [weak self] in self?.reload() }
    }

    private var groups: [AgentGroupView] { app.agents?.groups ?? [] }

    /// The agents in use in a group: the archived ones aren't counted.
    private func members(_ group: AgentGroupView) -> Int {
        let live = Set((app.agents?.agents ?? []).map(\.id))
        return group.agentIds.filter { live.contains($0) }.count
    }

    private func reload() {
        var s = NSDiffableDataSourceSnapshot<String, Row>()
        s.appendSections(["groups"])
        if groups.isEmpty {
            s.appendItems([Row(id: "none", kind: .note, title: "No groups yet. Add one here, then put agents in it from their editor.")])
        } else {
            s.appendItems(groups.map { group in
                Row(id: "group:\(group.id)", kind: .group(group.id), title: group.name, detail: AgentEdits.groupMembers(members(group)), hue: group.hue)
            })
        }
        s.appendSections(["add"])
        s.appendItems([Row(id: "add", kind: .add, title: "Add group")])
        dataSource.apply(s, animatingDifferences: false)
    }

    private func menu(for id: String) -> UIMenu {
        UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            guard let self, let group = self.groups.first(where: { $0.id == id }) else { return completion([]) }
            let colors = [UIAction(title: "No color", state: group.hue == nil ? .on : .off) { [weak self] _ in
                self?.save(group, hue: .some(nil))
            }] + AgentEdits.hues.map { hue in
                UIAction(title: AgentEdits.titled(hue), image: UIImage(systemName: "circle.fill")?.withTintColor(AgentLabels.hue(hue), renderingMode: .alwaysOriginal), state: group.hue == hue ? .on : .off) { [weak self] _ in
                    self?.save(group, hue: .some(hue))
                }
            }
            completion([
                UIAction(title: "Rename…", image: UIImage(systemName: "pencil")) { [weak self] _ in self?.rename(group) },
                UIMenu(title: "Color", image: UIImage(systemName: "paintpalette"), children: colors),
                UIAction(title: "Delete…", image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in self?.confirmDelete(group) },
            ])
        }])
    }

    private func failed(_ error: Error) {
        NSLog("group change failed: \(error)")
        Toast.show("Couldn't change the group: \(AgentEdits.problem(error))", in: view.window)
    }

    /// Writes the group with a new name or a new colour; what isn't changed
    /// stays as it is.
    private func save(_ group: AgentGroupView, name: String? = nil, hue: String?? = nil) {
        let draft = AgentGroupDraft(name: name ?? group.name, hue: hue ?? group.hue, leadAgentId: group.leadAgentId)
        do {
            try app.saveAgentGroup(group.id, draft)
        } catch {
            failed(error)
        }
    }

    private func nameAlert(title: String, action: String, name: String?, done: @escaping (String) -> Void) {
        let alert = UIAlertController(title: title, message: nil, preferredStyle: .alert)
        alert.addTextField { field in
            field.text = name
            field.placeholder = "Name"
            field.autocapitalizationType = .words
            field.accessibilityIdentifier = "groups-name"
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: action, style: .default) { [weak alert] _ in
            let typed = alert?.textFields?.first?.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            guard !typed.isEmpty else { return }
            done(typed)
        })
        present(alert, animated: true)
    }

    private func add() {
        nameAlert(title: "New group", action: "Add", name: nil) { [weak self] name in
            guard let self else { return }
            do {
                try self.app.saveAgentGroup(nil, AgentGroupDraft(name: name, hue: nil, leadAgentId: nil))
            } catch {
                self.failed(error)
            }
        }
    }

    private func rename(_ group: AgentGroupView) {
        nameAlert(title: "Rename group", action: "Rename", name: group.name) { [weak self] name in
            self?.save(group, name: name)
        }
    }

    private func confirmDelete(_ group: AgentGroupView) {
        let alert = UIAlertController(title: nil, message: AgentEdits.deleteGroupBody(group.name, members: members(group)), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Delete group", style: .destructive) { [weak self] _ in
            guard let self else { return }
            do {
                try self.app.deleteAgentGroup(group.id)
            } catch {
                self.failed(error)
            }
        })
        present(alert, animated: true)
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath) -> Bool {
        guard let row = dataSource.itemIdentifier(for: path) else { return false }
        switch row.kind {
        case .group, .add: return true
        case .note: return false
        }
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.kind {
        case let .group(id):
            if let group = groups.first(where: { $0.id == id }) { rename(group) }
        case .add: add()
        case .note: break
        }
    }
}
