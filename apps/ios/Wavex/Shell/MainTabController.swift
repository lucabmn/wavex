import UIKit

/// The phone's shell: a tab bar with Agents, Chats, Voice and Settings. Agents
/// carries the count of what urgently needs the person. Voice is no page of
/// its own: choosing it opens the call, as its button did before.
final class MainTabController: UIViewController, AppRouter, UITabBarControllerDelegate {
    private let app: AppModel

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    private let tabs = UITabBarController()
    private lazy var sessionsList = SessionsViewController(app: app)
    private lazy var nav = sessionsNav()
    private lazy var agentsNav = agentsTab()
    private lazy var settingsNav = settingsTab()
    /// Never shown: choosing it opens the call instead.
    private lazy var voiceTab = voicePlaceholder()
    private var voiceToken: AnyObject?
    private var appToken: AnyObject?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        tabs.delegate = self
        tabs.tabBar.tintColor = Palette.text
        tabs.setViewControllers(shownTabs(), animated: false)
        tabs.selectedViewController = nav
        addChild(tabs)
        tabs.view.frame = view.bounds
        tabs.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(tabs.view)
        tabs.didMove(toParent: self)
        voiceToken = app.voice.observe { [weak self] in self?.updateTabs() }
        appToken = app.observeWorkspace { [weak self] in self?.updateTabs() }
        updateTabs()
    }

    override var childForStatusBarStyle: UIViewController? { tabs.selectedViewController }

    private static func item(_ title: String, _ symbol: String, id: String) -> UITabBarItem {
        let item = UITabBarItem(title: title, image: UIImage(systemName: symbol), selectedImage: nil)
        item.accessibilityIdentifier = id
        return item
    }

    private func sessionsNav() -> UINavigationController {
        sessionsList.enableToolbarSearch()
        // The tab bar is the bottom bar now: search sits in the navigation
        // bar, and a new session starts from the button beside its menu.
        sessionsList.navigationItem.searchBarPlacementAllowsToolbarIntegration = false
        sessionsList.loadViewIfNeeded()
        sessionsList.navigationItem.rightBarButtonItems = [composeItem] + [sessionsList.navigationItem.rightBarButtonItem].compactMap { $0 }
        let nav = Self.nav(sessionsList)
        nav.tabBarItem = Self.item("Chats", "bubble.left.and.bubble.right", id: "bottom-chats")
        return nav
    }

    private func agentsTab() -> UINavigationController {
        let nav = Self.nav(AgentsViewController(app: app))
        nav.tabBarItem = Self.item("Agents", "person.2", id: "bottom-agents")
        return nav
    }

    private func settingsTab() -> UINavigationController {
        let nav = Self.nav(MoreViewController(app: app))
        nav.tabBarItem = Self.item("Settings", "gearshape", id: "bottom-settings")
        return nav
    }

    private func voicePlaceholder() -> UIViewController {
        let placeholder = UIViewController()
        placeholder.tabBarItem = Self.item("Voice", "waveform", id: "bottom-voice")
        return placeholder
    }

    private lazy var composeItem: UIBarButtonItem = {
        let item = UIBarButtonItem(image: UIImage(systemName: "square.and.pencil"), primaryAction: UIAction { [weak self] _ in self?.presentNewSession() })
        item.tintColor = Palette.text
        item.accessibilityLabel = "New session"
        item.accessibilityIdentifier = "new-session"
        return item
    }()

    /// Voice is offered while a call is on, or when one can be started.
    private var voiceShown: Bool { app.voice.live || app.voice.available }

    private func shownTabs() -> [UIViewController] {
        var shown: [UIViewController] = [agentsNav, nav]
        if voiceShown { shown.append(voiceTab) }
        shown.append(settingsNav)
        return shown
    }

    /// Whether the Voice tab last showed a call on; nil before it showed anything.
    private var voiceTabLive: Bool?

    /// Runs on every change of the app's state: the tab bar is only touched
    /// where what it shows changed.
    private func updateTabs() {
        let urgent = app.needsYou?.urgentCount ?? 0
        let badge = urgent > 0 ? "\(urgent)" : nil
        if agentsNav.tabBarItem.badgeValue != badge { agentsNav.tabBarItem.badgeValue = badge }
        let voice = app.voice
        if voiceTabLive != voice.live {
            voiceTabLive = voice.live
            // A new item rather than a changed one, so that the tab's button
            // takes its new identifier as well as its look.
            voiceTab.tabBarItem = voice.live
                ? Self.item("On call", "waveform.circle.fill", id: "voice-live")
                : Self.item("Voice", "waveform", id: "bottom-voice")
        }
        let label = voice.live ? "Voice call" : voice.entryTitle
        if voiceTab.tabBarItem.accessibilityLabel != label { voiceTab.tabBarItem.accessibilityLabel = label }
        let want = shownTabs()
        let have = tabs.viewControllers ?? []
        if have.count != want.count || zip(have, want).contains(where: { $0 !== $1 }) {
            let selected = tabs.selectedViewController
            tabs.setViewControllers(want, animated: false)
            if let selected, want.contains(where: { $0 === selected }) { tabs.selectedViewController = selected }
        }
    }

    func tabBarController(_ tabBarController: UITabBarController, shouldSelect viewController: UIViewController) -> Bool {
        guard viewController === voiceTab else { return true }
        openVoice(app: app, source: nil)
        return false
    }

    /// Where the tab bar sits, while it shows: a toast stays above it.
    func bottomBarFrame(in window: UIWindow) -> CGRect? {
        let bar = tabs.tabBar
        guard bar.window != nil, !bar.isHidden, bar.alpha > 0 else { return nil }
        if let shown = tabs.selectedViewController as? UINavigationController, shown.topViewController?.hidesBottomBarWhenPushed == true,
           shown.viewControllers.count > 1 {
            return nil
        }
        return bar.convert(bar.bounds, to: window)
    }

    static func nav(_ root: UIViewController) -> UINavigationController {
        let nav = UINavigationController(rootViewController: root)
        nav.navigationBar.prefersLargeTitles = true
        nav.navigationBar.largeTitleTextAttributes = [.font: Fonts.ui(.sansSemibold, 30), .foregroundColor: Palette.text]
        nav.navigationBar.titleTextAttributes = [.font: Fonts.ui(.sansSemibold, 17), .foregroundColor: Palette.text]
        nav.navigationBar.tintColor = Palette.text
        return nav
    }

    /// Shows the Chats tab: what opens a session or searches happens there.
    private func showChats() {
        if tabs.selectedViewController !== nav { tabs.selectedViewController = nav }
    }

    func presentNewSession(prompt: String? = nil) {
        let vc = NewSessionViewController(app: app, prompt: prompt) { [weak self] chatId, handoff in
            guard let self else { return }
            self.openSession(chatId, handoff: handoff)
        }
        let nav = UINavigationController(rootViewController: vc)
        nav.modalPresentationStyle = .pageSheet
        if let sheet = nav.sheetPresentationController {
            sheet.detents = [.large()]
            sheet.prefersGrabberVisible = true
        }
        present(nav, animated: true)
    }

    func showSettings() {
        if presentedViewController != nil { dismiss(animated: false) }
        tabs.selectedViewController = settingsNav
        settingsNav.popToRootViewController(animated: false)
    }

    func showAgents(agentId: String? = nil) {
        if presentedViewController != nil { dismiss(animated: false) }
        tabs.selectedViewController = agentsNav
        agentsNav.popToRootViewController(animated: false)
        if let agentId, let agents = agentsNav.viewControllers.first as? AgentsViewController {
            agents.showAgent(agentId, animated: false)
        }
    }

    func showRequest(_ itemId: String?) {
        showAgents(agentId: nil)
        if let itemId, let agents = agentsNav.viewControllers.first as? AgentsViewController {
            agents.showRequest(itemId, animated: false)
        }
    }

    func showSearch() {
        popToFrontPage()
        sessionsList.activateSearch()
    }

    func openSession(_ chatId: String, handoff: DraftHandoff?) {
        guard let handoff, let window = view.window else { return openSession(chatId) }
        guard let session = SessionViewController(app: app, chatId: chatId) else {
            return showSessionOpenError()
        }
        UIView.performWithoutAnimation {
            showChats()
            nav.popToRootViewController(animated: false)
            nav.pushViewController(session, animated: false)
            view.layoutIfNeeded()
            session.prepareArrival()
            presentedViewController?.view.endEditing(true)
            if let sheet = presentedViewController?.presentationController as? UISheetPresentationController {
                sheet.largestUndimmedDetentIdentifier = .large
            }
            presentedViewController?.presentationController?.containerView?.alpha = 0
        }
        DraftHandoffAnimator.run(handoff, into: session, window: window) { [weak self] in
            if self?.presentedViewController != nil { self?.dismiss(animated: false) }
        }
    }

    func popToFrontPage() {
        showChats()
        nav.popToRootViewController(animated: false)
    }

    private lazy var route = CompactSessionRoute<SessionViewController>(tabs: tabs, chats: nav, agents: agentsNav)

    func adoptSession(_ session: SessionViewController) {
        loadViewIfNeeded()
        route.adopt(session)
    }

    func releaseSession() -> (session: SessionViewController, companions: [UIViewController])? {
        guard isViewLoaded else { return nil }
        return route.release { page in
            // A subagent closes its transcript when popped. Reattach it
            // from the document, including nested subagents.
            guard let sub = page as? SubagentViewController else { return page }
            let row = app.sessionSubagents(sub.rootChatId).first { $0.docId == sub.docId }
            return SubagentViewController(app: app, parentId: sub.parentId, docId: sub.docId,
                                          title: sub.navigationItem.title ?? "", running: row.map { $0.state == .running } ?? true)
        }
    }

    func showSessionOpenError() {
        if presentedViewController != nil { dismiss(animated: false) }
        view.endEditing(true)
        popToFrontPage()
        view.layoutIfNeeded()
        Toast.show("Couldn't open session. Try again.", in: view.window)
    }

    func openSession(_ chatId: String) {
        guard let session = SessionViewController(app: app, chatId: chatId) else {
            return showSessionOpenError()
        }
        if presentedViewController != nil { dismiss(animated: true) }
        showChats()
        nav.popToRootViewController(animated: false)
        nav.pushViewController(session, animated: true)
    }
}

@MainActor
protocol SplitSession: AnyObject {
    var isCompanion: Bool { get }
    var relocating: Bool { get set }
}

extension SessionViewController: SplitSession {}

/// Only the selected tab contributes a session. Keep its back path intact
/// while the same controller lives in the split view's detail column.
@MainActor
final class CompactSessionRoute<Session: UIViewController & SplitSession> {
    private let tabs: UITabBarController
    private let chats: UINavigationController
    private let agents: UINavigationController
    private weak var released: Session?
    private weak var origin: UINavigationController?

    init(tabs: UITabBarController, chats: UINavigationController, agents: UINavigationController) {
        self.tabs = tabs
        self.chats = chats
        self.agents = agents
    }

    func release(reopen: (UIViewController) -> UIViewController = { $0 }) -> (session: Session, companions: [UIViewController])? {
        guard let source = tabs.selectedViewController as? UINavigationController,
              source === chats || source === agents else { return nil }
        let stack = source.viewControllers
        guard let index = stack.lastIndex(where: { ($0 as? Session)?.isCompanion == false }),
              index > 0, let session = stack[index] as? Session else { return nil }
        origin = source
        released = session
        for case let moving as Session in stack[index...] { moving.relocating = true }
        source.popToViewController(stack[index - 1], animated: false)
        return (session, stack.dropFirst(index + 1).map(reopen))
    }

    func adopt(_ session: Session) {
        let destination: UINavigationController
        if released === session, let origin {
            destination = origin
        } else {
            destination = chats
            chats.popToRootViewController(animated: false)
        }
        released = nil
        origin = nil
        tabs.selectedViewController = destination
        destination.pushViewController(session, animated: false)
        session.relocating = false
    }
}

extension UIViewController {
    var mainShell: MainTabController? {
        var ancestor = parent
        while let current = ancestor {
            if let shell = current as? MainTabController { return shell }
            ancestor = current.parent
        }
        return nil
    }
}
