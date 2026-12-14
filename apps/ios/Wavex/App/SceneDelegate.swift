import UIKit
import UserNotifications

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let app = AppModel()
    private weak var newsClient: CoreClient?
    private weak var reviewNavigation: UINavigationController?

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.overrideUserInterfaceStyle = UIUserInterfaceStyle(rawValue: UserDefaults.standard.integer(forKey: "appearance")) ?? .unspecified
        window.tintColor = Palette.accent
        self.window = window
        let push = PushNotifications.shared
        push.install(app: app)
        push.openChat = { [weak self] chatId in
            guard let router = self?.window?.rootViewController as? AppRouter else { return false }
            router.openSession(chatId)
            return true
        }
        push.openRequest = { [weak self] itemId in
            guard let router = self?.window?.rootViewController as? AppRouter else { return false }
            router.showRequest(itemId)
            return true
        }
        push.openReview = { [weak self] notice, intent, client in
            self?.presentReview(notice, intent: intent, client: client) ?? false
        }
        app.onSignedIn = { [weak self] in
            self?.showRoot(animated: true)
            self?.shellShown()
            self?.showOnboardingIfNeeded(animated: false)
        }
        app.onSignOut = { [weak self] in
            guard let self else { return }
            push.signingOut(client: self.app.client)
            self.app.signOutLocally()
            self.showRoot(animated: true)
        }
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-wallpaper"), i + 1 < args.count {
            if args[i + 1] == "none" {
                WallpaperStore.remove()
            } else if let image = UIImage(contentsOfFile: args[i + 1]) {
                WallpaperStore.set(image, name: (args[i + 1] as NSString).lastPathComponent)
            }
        }
        if let i = args.firstIndex(of: "-wallpaper-effect"), i + 1 < args.count,
           let effect = WallpaperStore.allEffects.first(where: { WallpaperStore.key($0) == args[i + 1] }) {
            WallpaperStore.effect = effect
        }
        if args.contains("-lab") {
            window.rootViewController = MainTabController.nav(TranscriptLabViewController())
        } else {
            showRoot(animated: false)
        }
        window.makeKeyAndVisible()
        if let response = connectionOptions.notificationResponse, let target = PushNotifications.target(response) {
            push.receive(target)
        }
        if !args.contains("-lab") { shellShown() }

        #if DEBUG
        if args.contains("-voice-preview") {
            app.voice.preview()
            if args.contains("-voice-stage") {
                DispatchQueue.main.async { [app] in window.rootViewController?.presentVoiceStage(app: app, source: nil) }
            }
        }
        #endif
        // Capture only a restored session, never a later sign-in or foreground.
        if connectionOptions.notificationResponse == nil, connectionOptions.urlContexts.isEmpty,
           connectionOptions.userActivities.isEmpty, connectionOptions.shortcutItem == nil,
           !args.contains(where: ["-route", "-onboarding", "-lab", "-voice-preview", "-voice-stage", "-dev", "-terminal-probe"].contains) {
            newsClient = app.client
        }
        showOnboardingIfNeeded()
        #if DEBUG
        TerminalProbe.runIfAsked(app: app, router: window.rootViewController as? AppRouter)
        #endif
        if let router = window.rootViewController as? AppRouter, let i = args.firstIndex(of: "-route"), i + 1 < args.count {
            let route = args[i + 1]
            DispatchQueue.main.async {
                if route.hasPrefix("chat:") { router.openSession(String(route.dropFirst(5))) }
                if route == "new" { router.presentNewSession(prompt: nil) }
                if route == "more" { router.showSettings() }
                if route == "agents" { router.showAgents(agentId: nil) }
                if route.hasPrefix("agents:") { router.showAgents(agentId: String(route.dropFirst(7))) }
                if route == "search" { router.showSearch() }
                #if DEBUG
                if route.hasPrefix("cloud") || route.hasPrefix("providers") || route.hasPrefix("accounts") || route == "billing" || route == "welcome" { self.openCloudRoute(route) }
                #endif
            }
        }
    }

    @MainActor private func showOnboardingIfNeeded(animated: Bool = true) {
        let args = ProcessInfo.processInfo.arguments
        let forced = args.firstIndex(of: "-onboarding")
        guard app.isSignedIn, forced != nil || OnboardingViewController.shouldShow(for: app) else { return }
        // Ordinary onboarding replaces release news for new accounts.
        if OnboardingViewController.shouldShow(for: app), let client = app.client {
            UserDefaults.standard.set(true, forKey: ReleaseNews.key(client.userId()))
        }
        var step = OnboardingViewController.Step.github
        if let i = forced, i + 1 < args.count {
            step = OnboardingViewController.Step(name: args[i + 1]) ?? .github
        }
        let onboarding = OnboardingViewController(app: app, step: step)
        onboarding.onFinish = { [weak self] startSession in
            guard startSession, let router = self?.window?.rootViewController as? AppRouter else { return }
            router.presentNewSession(prompt: nil)
        }
        DispatchQueue.main.async { [weak self] in
            self?.window?.rootViewController?.present(onboarding, animated: animated && !args.contains("-onboarding"))
        }
    }

    #if DEBUG
    @MainActor private func openCloudRoute(_ route: String) {
        guard let root = window?.rootViewController else { return }
        let parts = route.split(separator: ":").map(String.init)
        if parts.first == "providers" {
            return root.present(UINavigationController(rootViewController: ProvidersViewController(app: app, target: parts.dropFirst().first)), animated: false)
        }
        if parts.first == "accounts", let harness = parts.dropFirst().first, let host = app.hostOptions.first {
            let nav = UINavigationController(rootViewController: ProvidersViewController(app: app, target: host.id))
            nav.pushViewController(
                AgentAccountsViewController(app: app, target: .device(id: host.id, name: host.name, harness: harness, label: harness)),
                animated: false
            )
            return root.present(nav, animated: false)
        }
        if parts.first == "welcome" {
            let welcome = SignInViewController(app: app)
            welcome.modalPresentationStyle = .fullScreen
            return root.present(welcome, animated: false)
        }
        if parts.first == "billing" {
            return root.present(UINavigationController(rootViewController: BillingViewController(app: app)), animated: false)
        }
        let settings = CloudSettingsViewController(app: app)
        let nav = UINavigationController(rootViewController: settings)
        switch parts.dropFirst().first {
        case "billing": nav.pushViewController(BillingViewController(app: app), animated: false)
        case "agent":
            if let h = parts.dropFirst(2).first, let agent = CloudStore.agents.first(where: { $0.harness == h }) {
                nav.pushViewController(AgentAccountsViewController(app: app, target: .cloud(agent)), animated: false)
            }
        case "repos":
            root.present(UINavigationController(rootViewController: CloudRepoPickerViewController(app: app)), animated: false)
            return
        case "github":
            root.present(GitHubConnectViewController.sheet(app: app), animated: false)
            return
        default: break
        }
        root.present(nav, animated: false)
    }
    #endif

    private func shellShown() {
        guard app.isSignedIn else { return }
        if !app.isDemo { PushNotifications.shared.signedIn() }
        PushNotifications.shared.shellReady()
    }

    private func showRoot(animated: Bool) {
        guard let window else { return }
        let root: UIViewController = !app.isSignedIn ? SignInViewController(app: app) : SplitRootController(app: app)
        if let old = window.rootViewController, old.presentedViewController != nil {
            old.dismiss(animated: false)
        }
        guard animated, window.rootViewController != nil else {
            window.rootViewController = root
            return
        }
        UIView.transition(with: window, duration: 0.35, options: [.transitionCrossDissolve, .allowAnimatedContent]) {
            window.rootViewController = root
        }
    }

    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        newsClient = nil
        guard URLContexts.contains(where: { $0.url.scheme == "wavex" && $0.url.host == "voice" }),
              app.voice.live, let root = window?.rootViewController
        else { return }
        root.presentVoiceStage(app: app, source: nil)
    }

    private func presentReview(_ notice: RequestNotice, intent: RequestIntent, client: CoreClient) -> Bool {
        guard app.client === client, window?.windowScene?.activationState == .foregroundActive,
              var presenter = window?.rootViewController, presenter is AppRouter else { return false }
        while let next = presenter.presentedViewController { presenter = next }
        if let transition = presenter.transitionCoordinator,
           transition.animate(alongsideTransition: nil, completion: { _ in PushNotifications.shared.shellReady() }) {
            return false
        }
        if let news = presenter as? ReleaseNewsController {
            // Let the inbox requeue the review before retrying, even if dismissal is synchronous.
            news.dismiss(animated: false) {
                DispatchQueue.main.async { PushNotifications.shared.shellReady() }
            }
            return false
        }
        let review = AgentRequestViewController(app: app, notice: notice, intent: intent, client: client)
        if let nav = reviewNavigation, nav === presenter {
            nav.setViewControllers([review], animated: false)
        } else {
            let nav = UINavigationController(rootViewController: review)
            reviewNavigation = nav
            presenter.present(nav, animated: true)
        }
        return true
    }

    #if DEBUG
    private var presentedDemoReview = false
    #endif

    func sceneDidBecomeActive(_ scene: UIScene) {
        PushNotifications.shared.shellReady()
        offerReleaseNews()
        #if DEBUG
        let args = ProcessInfo.processInfo.arguments
        if app.isDemo, !presentedDemoReview, let client = app.client,
           let i = args.firstIndex(of: "-review-demo"), i + 1 < args.count,
           let notice = RequestNotice(kind: args[i + 1], deviceId: "dev-mac",
                                      id: args[i + 1] == "agent" ? "req-ledger" : "req-sentry") {
            if args.contains("-network-offline") { client.setNetworkOnline(online: false) }
            presentedDemoReview = presentReview(notice, intent: notice.kind == "agent" ? .approve : .decline, client: client)
        }
        #endif
    }

    private func offerReleaseNews() {
        defer { newsClient = nil }
        let push = PushNotifications.shared
        guard let newsClient, newsClient === app.client, !app.isDemo,
              let root = window?.rootViewController as? SplitRootController,
              window?.isKeyWindow == true, root.viewIfLoaded?.window != nil else { return }
        let defaults = UserDefaults.standard
        let key = ReleaseNews.key(newsClient.userId())
        guard ReleaseNews.shouldOffer(
            onboarded: !OnboardingViewController.shouldShow(for: app),
            seen: defaults.bool(forKey: key), demo: app.isDemo, routed: push.receivedTarget,
            busy: app.voice.live || root.currentChatId != nil || root.presentedViewController != nil
                || root.transitionCoordinator != nil
        ) else { return }

        let news = ReleaseNewsController()
        news.modalPresentationStyle = .formSheet
        news.onShown = { defaults.set(true, forKey: key) }
        news.onOpen = { [weak self, weak root, weak newsClient] topic in
            guard let self, let root, let newsClient, newsClient === self.app.client,
                  self.window?.rootViewController === root, root.presentedViewController == nil,
                  !self.app.voice.live, !push.receivedTarget else { return }
            switch topic {
            case .agents: root.showAgents(agentId: nil)
            case .settings: root.showSettings()
            }
        }
        root.present(news, animated: false)
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        app.didEnterBackground()
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        app.willEnterForeground()
    }
}

enum ReleaseNews: CaseIterable {
    case agents, settings

    static func key(_ user: String) -> String { "news.3.0:\(user)" }

    static func shouldOffer(onboarded: Bool, seen: Bool, demo: Bool, routed: Bool, busy: Bool) -> Bool {
        onboarded && !seen && !demo && !routed && !busy
    }

    var title: String { self == .agents ? "Agents and team" : "Voice and devices" }
    var action: String { self == .agents ? "Open Agents" : "Open Settings" }
    var detail: String {
        switch self {
        case .agents:
            return "Each agent keeps its main chat between tasks. Track work on the Board, answer requests in Needs you, and find your team’s agents."
        case .settings:
            return "Call an agent with Voice on a compatible device. In Settings, choose a voice and see which devices run your agents."
        }
    }
}

final class ReleaseNewsController: UIViewController {
    var onShown: (() -> Void)?
    var onOpen: ((ReleaseNews) -> Void)?

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        onShown?()
        onShown = nil
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        let scroll = UIScrollView()
        let stack = UIStackView()
        stack.axis = .vertical
        stack.spacing = 12
        scroll.translatesAutoresizingMaskIntoConstraints = false
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(scroll)
        scroll.addSubview(stack)
        let content = scroll.contentLayoutGuide
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: safe.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            stack.topAnchor.constraint(equalTo: content.topAnchor, constant: 28),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -20),
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -24),
            stack.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor, constant: -48),
        ])

        func label(_ text: String, _ style: UIFont.TextStyle) {
            let label = UILabel()
            label.font = .preferredFont(forTextStyle: style)
            label.adjustsFontForContentSizeCategory = true
            label.numberOfLines = 0
            label.text = text
            label.textColor = Palette.text
            if style != .body { label.accessibilityTraits.insert(.header) }
            stack.addArrangedSubview(label)
        }

        func button(_ title: String, topic: ReleaseNews?) {
            var config: UIButton.Configuration = topic == nil ? .plain() : .tinted()
            config.title = title
            config.buttonSize = .large
            config.titleLineBreakMode = .byWordWrapping
            let button = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in
                guard let self, self.presentedViewController == nil, !self.isBeingDismissed else { return }
                let open = self.onOpen
                self.dismiss(animated: true) { if let topic { open?(topic) } }
            })
            stack.addArrangedSubview(button)
            stack.setCustomSpacing(24, after: button)
        }

        label("What’s new in 3.0", .title1)
        for topic in ReleaseNews.allCases {
            label(topic.title, .headline)
            label(topic.detail, .body)
            button(topic.action, topic: topic)
        }
        button("Skip", topic: nil)
    }
}
