import UIKit
import UserNotifications

final class MoreViewController: UIViewController, UICollectionViewDelegate {
    private let app: AppModel
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<String, Row>!

    struct Row: Hashable {
        let id: String
        let title: String
        var subtitle: String?
        var symbol: String
        var tint: UIColor = Palette.secondary
        var accessory: Accessory = .disclosure
        var destructive = false
        var disabled = false
        var indent = 0
        var placement: DevicePlacement?
        var footnote = false
        /// A sandbox or a server of the person's: its row's menu has what
        /// can be done to it.
        var machine = false

        enum Accessory: Hashable {
            case disclosure
            case none
            case check(Bool)
            case dot(Bool)
            case toggle(Bool)
        }
    }

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
        title = "Settings"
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
        view.addSubview(collectionView)

        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Row> { [weak self] cell, _, row in
            var c = UIListContentConfiguration.subtitleCell()
            c.text = row.title
            c.textProperties.font = row.footnote ? Fonts.ui(.sans, 13) : Fonts.ui(.sansMedium, 16)
            c.textProperties.color = row.destructive ? Palette.danger : row.disabled ? Palette.tertiary : row.footnote ? Palette.secondary : Palette.text
            c.secondaryText = row.subtitle
            c.secondaryTextProperties.font = Fonts.ui(.sans, 13)
            c.secondaryTextProperties.color = Palette.secondary
            c.image = UIImage(systemName: row.symbol)
            c.imageProperties.tintColor = row.destructive ? Palette.danger : row.tint
            cell.contentConfiguration = c
            var bg = UIBackgroundConfiguration.listGroupedCell()
            bg.backgroundColor = Palette.elevated
            cell.backgroundConfiguration = bg
            switch row.accessory {
            case .disclosure: cell.accessories = [.disclosureIndicator()]
            case .none: cell.accessories = []
            case let .check(on): cell.accessories = on ? [.checkmark(options: .init(tintColor: Palette.accent))] : []
            case let .dot(online):
                let dot = UIView(frame: CGRect(x: 0, y: 0, width: 8, height: 8))
                dot.backgroundColor = online ? Palette.success : Palette.tertiary
                dot.layer.cornerRadius = 4
                cell.accessories = [.customView(configuration: .init(customView: dot, placement: .trailing()))]
            case let .toggle(on):
                let toggle = UISwitch()
                toggle.isOn = on
                toggle.isEnabled = !row.disabled
                toggle.onTintColor = Palette.accent
                toggle.accessibilityIdentifier = "toggle-\(row.id)"
                toggle.addAction(UIAction { [weak self, weak toggle] _ in
                    self?.toggled(row.id, toggle?.isOn ?? false)
                }, for: .valueChanged)
                cell.accessories = [.customView(configuration: .init(customView: toggle, placement: .trailing()))]
            }
            if let self, let menu = self.deviceMenu(row) {
                cell.accessories.append(.popUpMenu(menu, displayed: .always, options: .init(tintColor: Palette.text)))
            }
            cell.indentationLevel = row.indent
            cell.accessibilityIdentifier = "settings-\(row.id)"
        }
        let header = UICollectionView.SupplementaryRegistration<UICollectionViewListCell>(elementKind: UICollectionView.elementKindSectionHeader) { [weak self] view, _, path in
            var c = UIListContentConfiguration.groupedHeader()
            c.text = self?.dataSource.snapshot().sectionIdentifiers[path.section]
            view.contentConfiguration = c
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collectionView) { cv, path, row in
            cv.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }
        dataSource.supplementaryViewProvider = { cv, _, path in
            cv.dequeueConfiguredReusableSupplementary(using: header, for: path)
        }
        reload()
        wallpaperObserver = NotificationCenter.default.addObserver(forName: WallpaperStore.didChange, object: nil, queue: .main) { [weak self] _ in self?.reload() }
        appToken = app.observe { [weak self] in self?.reload() }
        workspaceToken = app.observeWorkspace { [weak self] in
            guard let self, self.deviceRows() != self.shownDevices else { return }
            self.reload()
        }
        cloudToken = app.cloud.observe { [weak self] in self?.reload() }
        app.cloud.refresh()
        foregroundObserver = NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
            self?.refreshNotificationStatus()
        }
    }

    private var foregroundObserver: NSObjectProtocol?

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if dataSource != nil { reload() }
        refreshNotificationStatus()
    }

    private var notificationStatus: UNAuthorizationStatus = .notDetermined

    private func refreshNotificationStatus() {
        Task { @MainActor in
            let status = await PushNotifications.shared.authorizationStatus()
            guard status != self.notificationStatus else { return }
            self.notificationStatus = status
            self.reload()
        }
    }

    private var notificationsOn: Bool {
        PushNotifications.shared.enabled && (notificationStatus == .authorized || notificationStatus == .provisional || notificationStatus == .ephemeral)
    }

    private func notificationRows() -> [Row] {
        var rows = [Row(id: "notify:enabled", title: "Notifications", subtitle: notificationStatus == .denied ? "Turned off in iOS Settings" : "When a session finishes, needs you or fails", symbol: "bell", accessory: .toggle(notificationsOn))]
        if notificationsOn {
            rows += PushNotifications.Kind.allCases.map { kind in
                let symbol: String = switch kind {
                case .done: "checkmark.circle"
                case .input: "questionmark.bubble"
                case .failed: "exclamationmark.triangle"
                }
                return Row(id: "notify:\(kind.rawValue)", title: kind.title, symbol: symbol, accessory: .toggle(PushNotifications.shared.isOn(kind)))
            }
        }
        return rows
    }

    private func toggled(_ id: String, _ on: Bool) {
        if id == "groupByProject" {
            app.groupByProject = on
            return
        }
        if id == "math:render" {
            MathSettings.render = on
            return reload()
        }
        let push = PushNotifications.shared
        if id == "notify:enabled" {
            guard on else {
                push.enabled = false
                return reload()
            }
            if notificationStatus == .denied {
                let alert = UIAlertController(title: "Notifications are off", message: "Allow notifications for Wavex in iOS Settings.", preferredStyle: .alert)
                alert.addAction(UIAlertAction(title: "Not Now", style: .cancel) { [weak self] _ in self?.reload() })
                alert.addAction(UIAlertAction(title: "Open Settings", style: .default) { [weak self] _ in
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                    self?.reload()
                })
                return present(alert, animated: true)
            }
            push.enabled = true
            Task { @MainActor in
                await push.requestPermission()
                self.notificationStatus = await push.authorizationStatus()
                self.reload()
            }
            return
        }
        if let kind = PushNotifications.Kind(rawValue: String(id.dropFirst("notify:".count))) {
            push.set(kind, on)
        }
    }

    private var wallpaperObserver: NSObjectProtocol?
    private var appToken: AnyObject?
    private var workspaceToken: AnyObject?
    private var cloudToken: AnyObject?
    private var shownDevices: [Row] = []
    private let privateCloud = PrivateCloudMachines()

    private func deviceRows() -> [Row] {
        guard let tree = app.deviceTree else { return [] }
        let cloudAgents = (app.agents?.agents ?? []).filter { $0.place == .cloud }
        privateCloud.update(cloudAgents, app: app) { [weak self] in self?.reload() }
        let names = Dictionary((app.agents?.agents ?? []).filter { $0.place != .cloud }.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        func row(_ device: DeviceNode, indent: Int = 0) -> Row {
            var facts = [AgentLabels.deviceKind(device.kind), AgentLabels.presence(device), device.version.map { "v\($0)" }].compactMap { $0 }
            if device.canPlace { facts.append("New agents: \(AgentLabels.placement(device.placement))") }
            var lines = [facts.joined(separator: " · ")]
            let agents = device.agentIds.compactMap { names[$0] }
            if !agents.isEmpty { lines.append("Agents: \(agents.joined(separator: ", "))") }
            return Row(
                id: "device:\(device.id)",
                title: device.name,
                subtitle: lines.joined(separator: "\n"),
                symbol: AgentLabels.deviceSymbol(device.kind),
                accessory: .dot(device.online || device.isSelf),
                indent: indent,
                placement: device.canPlace ? device.placement : nil,
                machine: (device.kind == .sandbox && device.parentDeviceId != nil) || (device.kind == .server && !device.isSelf)
            )
        }
        var rows: [Row] = []
        for computer in tree.computers {
            rows.append(row(computer.device))
            rows += computer.sandboxes.map { row($0, indent: 1) }
        }
        let assigned = Set(cloudAgents.map(\.runDeviceId))
        rows += tree.cloud.filter { !assigned.contains($0.id) }.map { row($0) }
        rows += cloudAgents.map { agent in
            Row(id: "private-cloud:\(agent.id)", title: agent.name, subtitle: privateCloud.description(agent),
                symbol: "cloud", accessory: .none)
        }
        rows += tree.phones.map { row($0) }
        rows += tree.straySandboxes.map { row($0) }
        if tree.allManual {
            rows.append(Row(
                id: "devices:manual",
                title: "Every computer is set to “Only by hand”, so a new agent nobody places has nowhere to go.",
                symbol: "exclamationmark.triangle",
                tint: Palette.warning,
                accessory: .none,
                footnote: true
            ))
        }
        return rows
    }

    /// How the person's accounts in other services stand, in a few words.
    private func integrationsSummary() -> String {
        guard let view = app.integrations(), view.known, view.available, !view.apps.isEmpty else {
            return "Accounts in other services"
        }
        let connected = view.apps.filter { $0.state == .connected }.map(\.name)
        if view.apps.contains(where: { $0.state == .broken }) { return "One needs connecting again" }
        return connected.isEmpty ? "None connected" : connected.joined(separator: ", ")
    }

    /// The device row's menu: where new agents go, and what can be done to
    /// a sandbox or a server.
    private func deviceMenu(_ row: Row) -> UIMenu? {
        guard row.id.hasPrefix("device:") else { return nil }
        let deviceId = String(row.id.dropFirst("device:".count))
        let placement = row.placement.map { placementMenu(row, $0) }
        guard row.machine, let node = deviceNode(deviceId) else { return placement }
        var sections: [UIMenuElement] = []
        if let placement { sections.append(UIMenu(title: placement.title, options: .displayInline, children: placement.children)) }
        switch node.kind {
        case .sandbox:
            guard let keeper = node.parentDeviceId else { break }
            let keeperName = deviceNode(keeper)?.name ?? keeper
            sections.append(DeviceActions.sandboxMenu(app: app, keeper: keeper, keeperName: keeperName, sandbox: node.id, host: self) { [weak self] in self?.reload() })
        case .server:
            let remove = UIAction(title: "Remove \(row.title)", image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in
                guard let self else { return }
                DeviceActions.removeServer(app: self.app, deviceId: deviceId, name: row.title, host: self) { [weak self] in self?.reload() }
            }
            sections.append(UIMenu(title: "", options: .displayInline, children: [remove]))
        case .computer, .cloud, .phone:
            break
        }
        return sections.isEmpty ? placement : UIMenu(title: row.title, children: sections)
    }

    private func deviceNode(_ id: String) -> DeviceNode? {
        guard let tree = app.deviceTree else { return nil }
        var all: [DeviceNode] = tree.computers.flatMap { [$0.device] + $0.sandboxes }
        all += tree.cloud
        all += tree.phones
        all += tree.straySandboxes
        return all.first { $0.id == id }
    }

    private func placementMenu(_ row: Row, _ current: DevicePlacement) -> UIMenu {
        let deviceId = String(row.id.dropFirst("device:".count))
        return UIMenu(title: "New agents on \(row.title)", children: AgentLabels.placements.map { placement in
            let action = UIAction(title: AgentLabels.placement(placement), subtitle: AgentLabels.placementDetail(placement)) { [weak self] _ in
                self?.app.setDevicePlacement(deviceId, placement)
                self?.reload()
            }
            action.state = placement == current ? .on : .off
            return action
        })
    }

    private func reload() {
        var s = NSDiffableDataSourceSnapshot<String, Row>()
        s.appendSections(["Account"])
        s.appendItems([
            Row(id: "account", title: app.accountName, subtitle: app.accountDetail, symbol: "person.crop.circle", accessory: .none),
        ])
        s.appendSections(["Agents"])
        var agents = [Row(id: "providers", title: "Providers", subtitle: "Agents and their accounts on each device", symbol: "cpu")]
        let demoCloud = app.isDemo && ProcessInfo.processInfo.arguments.contains("-cloud")
        if (!app.isDemo && app.cloud.available) || demoCloud {
            let cloud = app.cloud
            let github = cloud.githubAccount.map { "GitHub @\($0)" } ?? "Connect GitHub"
            agents.append(Row(id: "cloud", title: "Cloud", subtitle: cloud.problem?.title ?? github, symbol: "cloud"))
            let credits = cloud.credits.map { "\(CloudUI.credits($0)) credits" }
            let plan = cloud.billing?.plan.map { "\($0.name) plan" }
            agents.append(Row(id: "billing", title: "Billing", subtitle: [plan, credits].compactMap { $0 }.joined(separator: " · ").nonEmpty ?? "Plans and credits", symbol: "creditcard"))
        }
        agents.append(Row(id: "integrations", title: "Integrations", subtitle: integrationsSummary(), symbol: "link"))
        s.appendItems(agents)
        shownDevices = deviceRows()
        if app.deviceTree != nil {
            s.appendSections(["Devices"])
            s.appendItems(shownDevices + [Row(id: "devices:add-server", title: "Add a server", subtitle: DeviceActions.addBody, symbol: "plus.circle", tint: Palette.accent, accessory: .none)])
        }
        if app.voice.available {
            s.appendSections(["Voice"])
            s.appendItems([Row(id: "voice", title: "Voice", subtitle: app.voice.selectedStyle.map { "Codex voice · \($0.capitalized)" } ?? "Codex voice device and style", symbol: "waveform")])
        }
        s.appendSections(["Notifications"])
        s.appendItems(notificationRows())
        s.appendSections(["Appearance"])
        let style = UserDefaults.standard.integer(forKey: "appearance")
        s.appendItems([
            Row(id: "appearance:0", title: "System", symbol: "circle.lefthalf.filled", accessory: .check(style == 0)),
            Row(id: "appearance:1", title: "Light", symbol: "sun.max", accessory: .check(style == 1)),
            Row(id: "appearance:2", title: "Dark", symbol: "moon", accessory: .check(style == 2)),
        ])
        s.appendSections(["Wallpaper"])
        var wall = [Row(id: "wallpaper:choose", title: WallpaperStore.isSet ? "Change Wallpaper…" : "Choose Wallpaper…", subtitle: WallpaperStore.isSet ? WallpaperStore.name : "Shown behind new chats and the sessions list", symbol: "photo")]
        if WallpaperStore.isSet {
            let effect = WallpaperStore.effect
            wall.append(Row(id: "wallpaper:effect", title: "Effect", subtitle: "\(WallpaperStore.label(effect)) — \(WallpaperStore.detail(effect))", symbol: "wand.and.stars"))
            wall.append(Row(id: "wallpaper:remove", title: "Remove Wallpaper", symbol: "trash", accessory: .none, destructive: true))
        }
        s.appendItems(wall)
        s.appendSections(["Math"])
        var math = [Row(id: "math:render", title: "Render Math", subtitle: "Off shows LaTeX as its source", symbol: "function", accessory: .toggle(MathSettings.render))]
        if MathSettings.render {
            let face = MathSettings.face
            math.append(Row(id: "math:font", title: "Math Font", subtitle: "\(MathSettings.label(face)) — \(MathSettings.detail(face))", symbol: "textformat"))
            math.append(Row(id: "math:size", title: "Math Size", subtitle: "\(MathSettings.size)% of the text around it", symbol: "textformat.size"))
        }
        s.appendItems(math)
        s.appendSections(["Sessions"])
        s.appendItems([
            Row(id: "activity", title: "Activity", subtitle: app.activityOn ? "On — the chats that need you, in one list" : "Off", symbol: "tray.full"),
            Row(id: "groupByProject", title: "Group by Project", subtitle: app.activityOn ? "Not while Activity is on" : "Sessions outside your sections, under their project", symbol: "square.stack.3d.up", accessory: .toggle(app.groupByProject), disabled: app.activityOn),
            Row(id: "archived", title: "Archived Sessions", symbol: "archivebox"),
        ])
        s.appendSections([" "])
        s.appendItems([Row(id: "signout", title: "Sign Out", symbol: "rectangle.portrait.and.arrow.right", accessory: .none, destructive: true)])
        dataSource.apply(s, animatingDifferences: false)
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
        collectionView.deselectItem(at: path, animated: true)
        guard let row = dataSource.itemIdentifier(for: path) else { return }
        switch row.id {
        case "voice": navigationController?.pushViewController(VoiceViewController(app: app), animated: true)
        case "activity": navigationController?.pushViewController(ActivitySettingsViewController(app: app), animated: true)
        case "providers":
            navigationController?.pushViewController(ProvidersViewController(app: app), animated: true)
        case "cloud":
            navigationController?.pushViewController(CloudSettingsViewController(app: app), animated: true)
        case "billing":
            navigationController?.pushViewController(BillingViewController(app: app), animated: true)
        case "integrations":
            navigationController?.pushViewController(IntegrationsViewController(app: app), animated: true)
        case "devices:add-server":
            DeviceActions.addServer(app: app, host: self) { [weak self] in self?.reload() }
        case let id where id.hasPrefix("appearance:"):
            let style = Int(id.dropFirst(11)) ?? 0
            UserDefaults.standard.set(style, forKey: "appearance")
            view.window?.overrideUserInterfaceStyle = UIUserInterfaceStyle(rawValue: style) ?? .unspecified
            reload()
        case "wallpaper:choose":
            WallpaperPicker.present(from: self)
        case "wallpaper:effect":
            let sheet = UIAlertController(title: "Wallpaper Effect", message: nil, preferredStyle: .actionSheet)
            for e in WallpaperStore.allEffects {
                let action = UIAlertAction(title: WallpaperStore.label(e), style: .default) { _ in WallpaperStore.effect = e }
                action.setValue(e == WallpaperStore.effect, forKey: "checked")
                sheet.addAction(action)
            }
            sheet.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            sheet.popoverPresentationController?.sourceView = collectionView.cellForItem(at: path)
            present(sheet, animated: true)
        case "math:font":
            let sheet = UIAlertController(title: "Math Font", message: nil, preferredStyle: .actionSheet)
            for f in MathSettings.allFaces {
                let action = UIAlertAction(title: MathSettings.label(f), style: .default) { [weak self] _ in
                    MathSettings.face = f
                    self?.reload()
                }
                action.setValue(f == MathSettings.face, forKey: "checked")
                sheet.addAction(action)
            }
            sheet.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            sheet.popoverPresentationController?.sourceView = collectionView.cellForItem(at: path)
            present(sheet, animated: true)
        case "math:size":
            let sheet = UIAlertController(title: "Math Size", message: nil, preferredStyle: .actionSheet)
            for size in MathSettings.allSizes {
                let action = UIAlertAction(title: "\(size)%", style: .default) { [weak self] _ in
                    MathSettings.size = size
                    self?.reload()
                }
                action.setValue(size == MathSettings.size, forKey: "checked")
                sheet.addAction(action)
            }
            sheet.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            sheet.popoverPresentationController?.sourceView = collectionView.cellForItem(at: path)
            present(sheet, animated: true)
        case "wallpaper:remove":
            WallpaperStore.remove()
        // A device's placement is picked from its row's pop-up menu, as on
        // the Providers and Voice pages; the tap opens that menu.
        case "archived":
            navigationController?.pushViewController(FolderViewController(app: app, folder: FolderRowVM(id: "archived", name: "Archived", count: 0, symbol: "archivebox")), animated: true)
        case "signout":
            let alert = UIAlertController(title: "Sign out?", message: "Local drafts stay on this device.", preferredStyle: .actionSheet)
            alert.addAction(UIAlertAction(title: "Sign Out", style: .destructive) { [weak self] _ in self?.app.signOut() })
            alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            alert.popoverPresentationController?.sourceView = collectionView.cellForItem(at: path)
            present(alert, animated: true)
        default:
            break
        }
    }
}
