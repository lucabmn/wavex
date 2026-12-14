import UIKit

protocol AppRouter: AnyObject {
    func openSession(_ chatId: String)
    func presentNewSession(prompt: String?)
    func showSettings()
    func showAgents(agentId: String?)
    /// The agents page, with the card of a request in Needs you open on
    /// it (by the item's id), or just the page for `nil`.
    func showRequest(_ itemId: String?)
    func showSearch()
}

final class SplitRootController: UISplitViewController, UISplitViewControllerDelegate, UINavigationControllerDelegate, AppRouter {
    private let app: AppModel
    private let sidebar: SidebarViewController
    private let detail = UINavigationController()
    private let inspector = UINavigationController()
    private var inspectorChatId: String?
    private var modeBeforeInspector: UISplitViewController.DisplayMode?
    private lazy var tabs = MainTabController(app: app)
    private(set) var currentChatId: String?

    init(app: AppModel) {
        self.app = app
        self.sidebar = SidebarViewController(app: app)
        super.init(style: .doubleColumn)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        delegate = self
        preferredDisplayMode = .oneBesideSecondary
        preferredSplitBehavior = .tile
        preferredPrimaryColumnWidth = 360
        minimumPrimaryColumnWidth = 320
        maximumPrimaryColumnWidth = 400
        primaryBackgroundStyle = .none
        displayModeButtonVisibility = .never
        setViewController(sidebar, for: .primary)
        detail.navigationBar.titleTextAttributes = [.font: Fonts.ui(.sansSemibold, 17), .foregroundColor: Palette.text]
        detail.navigationBar.tintColor = Palette.text
        detail.delegate = self
        setViewController(detail, for: .secondary)
        inspector.navigationBar.titleTextAttributes = [.font: Fonts.ui(.sansSemibold, 17), .foregroundColor: Palette.text]
        inspector.navigationBar.tintColor = Palette.text
        inspector.view.backgroundColor = Palette.background
        preferredInspectorColumnWidth = 400
        minimumInspectorColumnWidth = 340
        maximumInspectorColumnWidth = 480
        setViewController(inspector, for: .inspector)
        hide(.inspector)
        setViewController(tabs, for: .compact)
        registerForTraitChanges([UITraitVerticalSizeClass.self]) { (self: SplitRootController, _) in
            self.syncCollapse()
        }
        syncCollapse()
    }

    private func syncCollapse() {
        if traitCollection.verticalSizeClass == .compact {
            traitOverrides.horizontalSizeClass = .compact
        } else if traitOverrides.contains(UITraitHorizontalSizeClass.self) {
            traitOverrides.remove(UITraitHorizontalSizeClass.self)
        }
    }

    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        if !isCollapsed, detail.viewControllers.isEmpty { showDraft(prompt: nil, focus: false) }
    }

    override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        let minimum: CGFloat = view.bounds.width < 700 ? 280 : 320
        if minimumPrimaryColumnWidth != minimum { minimumPrimaryColumnWidth = minimum }
    }

    override var keyCommands: [UIKeyCommand]? {
        [
            UIKeyCommand(title: "New Session", action: #selector(newSessionCommand), input: "n", modifierFlags: .command),
            UIKeyCommand(title: "Search", action: #selector(searchCommand), input: "f", modifierFlags: [.command, .shift]),
            UIKeyCommand(title: "Toggle Sidebar", action: #selector(toggleSidebarCommand), input: "b", modifierFlags: .command),
        ]
    }

    @objc private func newSessionCommand() { presentNewSession(prompt: nil) }
    @objc private func searchCommand() { showSearch() }
    @objc private func toggleSidebarCommand() {
        setSidebarShown(displayMode == .secondaryOnly)
    }

    func setSidebarShown(_ shown: Bool) {
        modeBeforeInspector = nil
        UIView.animate(withDuration: 0.3) {
            self.preferredDisplayMode = shown ? .oneBesideSecondary : .secondaryOnly
        }
    }

    private func syncDetailChrome(mode: UISplitViewController.DisplayMode? = nil, animated: Bool = false) {
        guard let root = detail.viewControllers.first else { return }
        let hidden = !isCollapsed && (mode ?? displayMode) == .secondaryOnly
        var items: [UIBarButtonItem] = []
        if hidden {
            let show = UIBarButtonItem(image: UIImage(systemName: "sidebar.left"), primaryAction: UIAction { [weak self] _ in
                self?.setSidebarShown(true)
            })
            show.accessibilityLabel = "Show Sidebar"
            show.accessibilityIdentifier = "sidebar-show"
            show.menuRepresentation = UIAction(title: "Show Sidebar", image: UIImage(systemName: "sidebar.left")) { [weak self] _ in
                self?.setSidebarShown(true)
            }
            items.append(show)
            if !(root is NewSessionViewController) {
                let compose = UIBarButtonItem(image: UIImage(systemName: "square.and.pencil"), primaryAction: UIAction { [weak self] _ in
                    self?.presentNewSession(prompt: nil)
                })
                compose.accessibilityLabel = "New session"
                compose.accessibilityIdentifier = "detail-new-session"
                compose.menuRepresentation = UIAction(title: "New Session", image: UIImage(systemName: "square.and.pencil")) { [weak self] _ in
                    self?.presentNewSession(prompt: nil)
                }
                items.append(compose)
            }
        }
        let current = root.navigationItem.leftBarButtonItems ?? []
        guard current.map(\.accessibilityIdentifier) != items.map(\.accessibilityIdentifier) else { return }
        root.navigationItem.leftItemsSupplementBackButton = true
        root.navigationItem.setLeftBarButtonItems(items.isEmpty ? nil : items, animated: animated)
    }

    func splitViewController(_ svc: UISplitViewController, willChangeTo displayMode: UISplitViewController.DisplayMode) {
        syncDetailChrome(mode: displayMode, animated: view.window != nil)
    }

    private var revealCompanionsOnExpand = false

    func splitViewControllerDidExpand(_ svc: UISplitViewController) {
        syncDetailChrome()
        if revealCompanionsOnExpand, let currentChatId, inspectorChatId == currentChatId {
            revealInspector()
        }
        revealCompanionsOnExpand = false
        if let currentChatId {
            followInspector(to: currentChatId)
        } else if inspectorShown {
            hideCompanions()
        }
    }

    func navigationController(_ nav: UINavigationController, willShow vc: UIViewController, animated: Bool) {
        if nav === detail { syncDetailChrome() }
    }

    func openSession(_ chatId: String) {
        if presentedViewController != nil { dismiss(animated: true) }
        guard !isCollapsed else { return tabs.openSession(chatId) }
        if currentChatId == chatId, detail.viewControllers.first is SessionViewController { return }
        followInspector(to: chatId)
        guard let session = SessionViewController(app: app, chatId: chatId) else {
            return showSessionOpenError()
        }
        currentChatId = chatId
        sidebar.currentChatId = chatId
        detail.setViewControllers([session], animated: false)
    }

    private func showSessionOpenError() {
        if presentedViewController != nil { dismiss(animated: false) }
        view.endEditing(true)
        showDraft(prompt: nil, focus: false)
        sidebar.showSessions()
        show(.primary)
        Toast.show("Couldn't open session. Try again.", in: view.window)
    }

    func presentNewSession(prompt: String?) {
        guard !isCollapsed else { return tabs.presentNewSession(prompt: prompt) }
        showDraft(prompt: prompt, focus: true)
    }

    func showDraft(prompt: String?, focus: Bool) {
        currentChatId = nil
        sidebar.currentChatId = nil
        if inspectorShown { hideCompanions() }
        let draft = NewSessionViewController(app: app, prompt: prompt, embedded: true) { [weak self] chatId, handoff in
            guard let self, let handoff, let window = self.view.window, !self.isCollapsed else {
                self?.openSession(chatId)
                return
            }
            guard let session = SessionViewController(app: self.app, chatId: chatId) else {
                return self.showSessionOpenError()
            }
            self.currentChatId = chatId
            self.sidebar.currentChatId = chatId
            UIView.performWithoutAnimation {
                self.detail.setViewControllers([session], animated: false)
                self.view.layoutIfNeeded()
                session.prepareArrival()
            }
            DraftHandoffAnimator.run(handoff, into: session, window: window)
        }
        draft.focusOnAppear = focus
        detail.setViewControllers([draft], animated: false)
    }

    func showSettings() {
        guard !isCollapsed else { return tabs.showSettings() }
        let nav = MainTabController.nav(MoreViewController(app: app))
        nav.modalPresentationStyle = .formSheet
        nav.topViewController?.navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .done, primaryAction: UIAction { [weak nav] _ in
            nav?.dismiss(animated: true)
        })
        present(nav, animated: true)
    }

    func showAgents(agentId: String?) {
        guard !isCollapsed else { return tabs.showAgents(agentId: agentId) }
        if presentedViewController != nil { dismiss(animated: false) }
        let agents = AgentsViewController(app: app)
        let nav = MainTabController.nav(agents)
        nav.modalPresentationStyle = .formSheet
        // On the left: the right holds the page's own New agent and Groups.
        agents.navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .done, primaryAction: UIAction { [weak nav] _ in
            nav?.dismiss(animated: true)
        })
        if let agentId { agents.showAgent(agentId, animated: false) }
        present(nav, animated: true)
    }

    func showRequest(_ itemId: String?) {
        guard !isCollapsed else { return tabs.showRequest(itemId) }
        showAgents(agentId: nil)
        guard let itemId, let agents = (presentedViewController as? UINavigationController)?.viewControllers.first as? AgentsViewController else { return }
        agents.showRequest(itemId, animated: false)
    }

    func showSearch() {
        guard !isCollapsed else { return tabs.showSearch() }
        if displayMode == .secondaryOnly { show(.primary) }
        sidebar.focusSearch()
    }

    func sessionDidAppear(_ chatId: String) {
        currentChatId = chatId
        sidebar.currentChatId = chatId
        followInspector(to: chatId)
    }

    private var inspectorShown: Bool { isShowing(.inspector) }

    func toggleCompanions(for chatId: String, section: CompanionsViewController.Section?) {
        if inspectorShown, inspectorChatId == chatId, inspector.viewControllers.count == 1 {
            return hideCompanions()
        }
        let root = companionsRoot(for: chatId)
        root.initialSection = section
        inspector.setViewControllers([root], animated: false)
        revealInspector()
    }

    func sidebarToolbarMidY(in window: UIWindow) -> CGFloat? {
        guard !isCollapsed, displayMode != .secondaryOnly else { return nil }
        return sidebar.toolbarMidY(in: window)
    }

    func showCompanion(_ vc: UIViewController, for chatId: String) {
        let root = companionsRoot(for: chatId)
        if inspectorShown, inspector.viewControllers.first === root {
            inspector.setViewControllers([root, vc], animated: true)
        } else {
            inspector.setViewControllers([root, vc], animated: false)
            revealInspector()
        }
    }

    func closeCompanion(_ vc: UIViewController) {
        if inspector.viewControllers.count > 1, inspector.viewControllers.last === vc {
            inspector.popViewController(animated: true)
        } else {
            hideCompanions()
        }
    }

    func hideCompanions() {
        view.endEditing(true)
        hide(.inspector)
        if let mode = modeBeforeInspector {
            modeBeforeInspector = nil
            UIView.animate(withDuration: 0.3) { self.preferredDisplayMode = mode }
        }
    }

    private func companionsRoot(for chatId: String) -> CompanionsViewController {
        if inspectorChatId == chatId, let root = inspector.viewControllers.first as? CompanionsViewController { return root }
        inspectorChatId = chatId
        let root = CompanionsViewController(app: app, chatId: chatId, inSheet: false)
        root.close = { [weak self] in self?.hideCompanions() }
        root.showsClose = isCollapsed
        root.open = { [weak self] vc in self?.inspector.pushViewController(vc, animated: true) }
        root.openSideChat = { [weak self] id in
            guard let self, let vc = SessionViewController(app: self.app, chatId: id) else { return }
            vc.isCompanion = true
            self.inspector.pushViewController(vc, animated: true)
        }
        return root
    }

    private func revealInspector() {
        if view.bounds.width < 1100, displayMode != .secondaryOnly, modeBeforeInspector == nil {
            modeBeforeInspector = preferredDisplayMode
            UIView.animate(withDuration: 0.3) { self.preferredDisplayMode = .secondaryOnly }
        }
        show(.inspector)
    }

    private func followInspector(to chatId: String) {
        guard inspectorShown, inspectorChatId != chatId else { return }
        // A team's chat has no companions: the column closes instead of following.
        if app.teamChat(chatId) != nil { return hideCompanions() }
        inspector.setViewControllers([companionsRoot(for: chatId)], animated: false)
    }

    func sessionDidClose(_ chatId: String) {
        guard isCollapsed, currentChatId == chatId else { return }
        currentChatId = nil
        sidebar.currentChatId = nil
    }

    func splitViewController(_ svc: UISplitViewController, topColumnForCollapsingToProposedTopColumn proposed: UISplitViewController.Column) -> UISplitViewController.Column {
        if let mode = modeBeforeInspector { preferredDisplayMode = mode }
        modeBeforeInspector = nil
        (inspector.viewControllers.first as? CompanionsViewController)?.showsClose = true
        if let session = detail.viewControllers.first as? SessionViewController {
            session.navigationItem.leftBarButtonItems = nil
            session.relocating = true
            detail.setViewControllers([], animated: false)
            tabs.adoptSession(session)
        }
        return .compact
    }

    func splitViewController(_ svc: UISplitViewController, displayModeForExpandingToProposedDisplayMode proposed: UISplitViewController.DisplayMode) -> UISplitViewController.DisplayMode {
        (inspector.viewControllers.first as? CompanionsViewController)?.showsClose = false
        guard let (session, companions) = tabs.releaseSession() else {
            // A closed chat or a different tab leaves no session to restore.
            // Keep any embedded draft and the compact tab's own back stack.
            currentChatId = nil
            sidebar.currentChatId = nil
            if detail.viewControllers.isEmpty { showDraft(prompt: nil, focus: false) }
            return proposed
        }
        sessionDidAppear(session.chatId)
        detail.setViewControllers([session], animated: false)
        session.relocating = false
        if !companions.isEmpty {
            let root = companionsRoot(for: session.chatId)
            root.showsClose = false
            inspector.setViewControllers([root] + companions, animated: false)
            for case let side as SessionViewController in companions { side.relocating = false }
            revealCompanionsOnExpand = true
        }
        return proposed
    }
}

final class SidebarViewController: UIViewController, UISearchResultsUpdating {
    private let app: AppModel
    private let list: SessionsViewController
    private let nav: UINavigationController
    private let search = UISearchController(searchResultsController: nil)
    private var voiceBar: VoiceBarItem?
    private let toolbarProbe = UIView(frame: .zero)
    private var voiceToken: AnyObject?
    private var workspaceToken: AnyObject?

    var currentChatId: String? {
        get { list.currentChatId }
        set { list.currentChatId = newValue }
    }

    func toolbarMidY(in window: UIWindow) -> CGFloat? {
        guard !nav.isToolbarHidden, toolbarProbe.window === window else { return nil }
        return toolbarProbe.convert(CGPoint.zero, to: window).y
    }

    init(app: AppModel) {
        self.app = app
        self.list = SessionsViewController(app: app)
        self.nav = MainTabController.nav(list)
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        addChild(nav)
        nav.view.frame = view.bounds
        nav.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(nav.view)
        nav.didMove(toParent: self)

        _ = list.view
        search.searchResultsUpdater = self
        search.obscuresBackgroundDuringPresentation = false
        search.hidesNavigationBarDuringPresentation = false
        search.searchBar.placeholder = "Search"
        search.searchBar.searchTextField.accessibilityIdentifier = "sidebar-search"
        list.navigationItem.searchController = search
        list.navigationItem.hidesSearchBarWhenScrolling = false
        list.navigationItem.preferredSearchBarPlacement = .stacked
        let settings = UIBarButtonItem(image: UIImage(systemName: "gearshape"), primaryAction: UIAction { [weak self] _ in
            self?.router?.showSettings()
        })
        settings.accessibilityLabel = "Settings"
        settings.accessibilityIdentifier = "sidebar-settings"
        let agents = UIBarButtonItem(image: UIImage(systemName: "person.2"), primaryAction: UIAction { [weak self] _ in
            self?.router?.showAgents(agentId: nil)
        })
        agents.accessibilityLabel = "Agents"
        agents.accessibilityIdentifier = "sidebar-agents"
        let options = UIBarButtonItem(image: UIImage(systemName: "ellipsis"), menu: list.optionsMenu())
        options.accessibilityIdentifier = "sessions-options"
        options.accessibilityLabel = "Options"
        let compose = UIBarButtonItem(image: UIImage(systemName: "plus"), primaryAction: UIAction { [weak self] _ in
            self?.router?.presentNewSession(prompt: nil)
        })
        compose.style = .prominent
        compose.tintColor = Palette.accent
        compose.accessibilityLabel = "New session"
        compose.accessibilityIdentifier = "new-session"
        list.navigationItem.rightBarButtonItem = nil
        let hide = UIBarButtonItem(image: UIImage(systemName: "sidebar.left"), primaryAction: UIAction { [weak self] _ in
            (self?.splitViewController as? SplitRootController)?.setSidebarShown(false)
        })
        hide.accessibilityLabel = "Hide Sidebar"
        hide.accessibilityIdentifier = "sidebar-hide"
        list.navigationItem.leftBarButtonItem = hide
        toolbarProbe.isUserInteractionEnabled = false
        let probe = UIBarButtonItem(customView: toolbarProbe)
        probe.hidesSharedBackground = true
        probe.sharesBackground = false
        probe.isAccessibilityElement = false
        list.toolbarItems = [settings, agents, options, .flexibleSpace(), probe, compose]
        nav.isToolbarHidden = false
        let voiceBar = VoiceBarItem(app: app, host: self)
        self.voiceBar = voiceBar
        let syncVoice = { [weak self, weak voiceBar] in
            guard let self, let voiceBar else { return }
            agents.badge = AgentLabels.badge(self.app.needsYou?.urgentCount ?? 0)
            let items = voiceBar.visible ? [settings, agents, options, .flexibleSpace(), probe, voiceBar.item, compose] : [settings, agents, options, .flexibleSpace(), probe, compose]
            if self.list.toolbarItems?.count != items.count {
                self.list.setToolbarItems(items, animated: self.view.window != nil)
            }
        }
        voiceToken = app.voice.observe(syncVoice)
        workspaceToken = app.observe(syncVoice)
        syncVoice()

        let edge = UIView()
        edge.backgroundColor = Palette.hairline
        edge.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(edge)
        NSLayoutConstraint.activate([
            edge.topAnchor.constraint(equalTo: view.topAnchor),
            edge.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            edge.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            edge.widthAnchor.constraint(equalToConstant: 1 / max(1, traitCollection.displayScale)),
        ])
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        navigationController?.setNavigationBarHidden(true, animated: false)
    }

    func updateSearchResults(for searchController: UISearchController) {
        list.query = searchController.searchBar.text ?? ""
    }

    func focusSearch() {
        nav.popToRootViewController(animated: false)
        search.searchBar.becomeFirstResponder()
    }

    func showSessions() {
        search.isActive = false
        search.searchBar.text = ""
        list.query = ""
        nav.popToRootViewController(animated: false)
    }
}

extension UIViewController {
    var router: AppRouter? { view.window?.rootViewController as? AppRouter }
}
