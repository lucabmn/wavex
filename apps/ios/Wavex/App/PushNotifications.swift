import UIKit
import UserNotifications

enum RequestIntent: String, CaseIterable {
    case approve = "WAVEX_APPROVE_REQUEST"
    case decline = "WAVEX_DECLINE_REQUEST"

    var title: String { self == .approve ? "Approve" : "Decline" }
    var confirmation: String { self == .approve ? "Confirm approval" : "Confirm decline" }
}

@MainActor
final class PushNotifications: NSObject, UNUserNotificationCenterDelegate {
    static let shared = PushNotifications()

    enum Kind: String, CaseIterable {
        case done, input, failed

        var title: String {
            switch self {
            case .done: "Run finished"
            case .input: "Waiting on your input"
            case .failed: "Run failed"
            }
        }
    }

    private weak var app: AppModel?
    private var token: String?
    private var inbox = PushInbox()
    private var activeClient: CoreClient? { app?.isDemo == false ? app?.client : nil }
    var openChat: ((String) -> Bool)?
    /// Opens a request's card by its item in Needs you
    /// (`agent-request:<device>:<id>`, `mcp:<device>:<id>`), or Needs you
    /// itself for `nil`.
    var openRequest: ((String?) -> Bool)?
    var openReview: ((RequestNotice, RequestIntent, CoreClient) -> Bool)?
    private var workspaceToken: AnyObject?

    /// Actions only select a review. The answer belongs to the foreground screen.
    nonisolated static let requestCategories = ["WAVEX_MCP_REQUEST", "WAVEX_AGENT_REQUEST"]
    nonisolated static let viewRequestAction = "WAVEX_VIEW_REQUEST"

    private let defaults = UserDefaults.standard
    private static let enabledKey = "notifications.enabled"
    private static let askedKey = "notifications.asked"

    var enabled: Bool {
        get { defaults.object(forKey: Self.enabledKey) as? Bool ?? true }
        set {
            defaults.set(newValue, forKey: Self.enabledKey)
            Task { await self.sync() }
        }
    }

    func isOn(_ kind: Kind) -> Bool { defaults.object(forKey: "notifications.\(kind.rawValue)") as? Bool ?? true }

    func set(_ kind: Kind, _ on: Bool) {
        defaults.set(on, forKey: "notifications.\(kind.rawValue)")
        Task { await self.sync() }
    }

    private var prefs: PushPrefs { PushPrefs(done: isOn(.done), input: isOn(.input), failed: isOn(.failed), requests: true) }

    nonisolated static func categories() -> Set<UNNotificationCategory> {
        let actions = RequestIntent.allCases.map {
            UNNotificationAction(identifier: $0.rawValue, title: $0.title, options: [.foreground, .authenticationRequired])
        }
        let view = UNNotificationAction(identifier: viewRequestAction, title: "View", options: [.foreground])
        return Set(requestCategories.map {
            UNNotificationCategory(identifier: $0, actions: actions + [view], intentIdentifiers: [], options: [])
        })
    }

    func install(app: AppModel) {
        self.app = app
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories(Self.categories())
        workspaceToken = app.observeWorkspace { [weak self] in self?.requestsChanged() }
        requestsChanged()
    }

    /// Only remove notices this client has actually seen waiting. A cold
    /// start may receive the notification before the first workspace read.
    private func requestsChanged() {
        let client = activeClient
        inbox.bind(to: client)
        guard client != nil, let items = app?.needsYou?.items else { return }
        let gone = inbox.update(items.compactMap { item -> RequestNotice? in
            guard let request = item.request,
                  let notice = RequestNotice(kind: item.kind, deviceId: request.deviceId, id: request.id),
                  notice.itemId == item.id else { return nil }
            return notice
        })
        if !gone.isEmpty {
            UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: Array(gone))
        }
    }

    func signedIn() {
        requestsChanged()
        guard let client = activeClient else { return }
        Task {
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            if activeClient === client, Self.allowed(settings.authorizationStatus) {
                UIApplication.shared.registerForRemoteNotifications()
            }
        }
    }

    func askAfterFirstSession() {
        guard app?.isDemo == false, enabled, !defaults.bool(forKey: Self.askedKey) else { return }
        defaults.set(true, forKey: Self.askedKey)
        Task { _ = await self.requestPermission() }
    }

    @discardableResult
    func requestPermission() async -> Bool {
        let center = UNUserNotificationCenter.current()
        let status = await center.notificationSettings().authorizationStatus
        let granted: Bool
        if status == .notDetermined {
            granted = (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        } else {
            granted = Self.allowed(status)
        }
        if granted { UIApplication.shared.registerForRemoteNotifications() }
        return granted
    }

    func authorizationStatus() async -> UNAuthorizationStatus {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    private static func allowed(_ status: UNAuthorizationStatus) -> Bool {
        status == .authorized || status == .provisional || status == .ephemeral
    }

    func signingOut(client: CoreClient?) {
        inbox.bind(to: nil)
        token = nil
        if let client { Task.detached { try? await client.unregisterPushTarget() } }
        UIApplication.shared.unregisterForRemoteNotifications()
        Task {
            let center = UNUserNotificationCenter.current()
            let delivered = await center.deliveredNotifications()
            let ids = delivered.compactMap { notification -> String? in
                let request = notification.request
                guard inbox.shouldClearAfterSignOut(category: request.content.categoryIdentifier) else { return nil }
                return request.identifier
            }
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }

    func didRegister(deviceToken: Data) {
        token = deviceToken.map { String(format: "%02x", $0) }.joined()
        Task { await sync() }
    }

    func didFailToRegister(_ error: Error) {
        NSLog("push registration failed: \(error)")
    }

    private func sync() async {
        guard let client = app?.client, app?.isDemo == false else { return }
        do {
            if enabled, let token {
                try await client.registerPushTarget(token: token, environment: Self.apnsEnvironment, prefs: prefs)
            } else if !enabled {
                try await client.unregisterPushTarget()
            }
        } catch {
            NSLog("push target sync failed: \(error)")
        }
    }

    static let apnsEnvironment: String = {
        #if targetEnvironment(simulator)
        return "sandbox"
        #else
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
              let data = try? Data(contentsOf: url),
              let text = String(data: data, encoding: .isoLatin1)
        else { return "production" }
        return text.range(of: "<key>aps-environment</key>\\s*<string>development</string>", options: .regularExpression) != nil
            ? "sandbox" : "production"
        #endif
    }()

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let target = Self.target(response)
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                if let target { self.receive(target) }
            }
            completionHandler()
        }
    }

    // Even a target already drained by shellReady owns this launch.
    private(set) var receivedTarget = false

    func receive(_ target: PushInbox.Target) {
        receivedTarget = true
        inbox.enqueue(target)
        shellReady()
    }

    nonisolated static func target(_ response: UNNotificationResponse) -> PushInbox.Target? {
        let content = response.notification.request.content
        return target(content.userInfo, category: content.categoryIdentifier, action: response.actionIdentifier)
    }

    nonisolated static func target(_ info: [AnyHashable: Any], category: String, action: String) -> PushInbox.Target? {
        if let intent = RequestIntent(rawValue: action) {
            guard info["category"] as? String == "request", info["chatId"] == nil,
                  let notice = notice(info["request"] as? [String: Any]), notice.category == category else { return nil }
            return .review(notice, intent)
        }
        guard action == UNNotificationDefaultActionIdentifier || action == viewRequestAction else { return nil }
        if info["category"] as? String == "request" {
            guard info["chatId"] == nil else { return .request(nil) }
            return .request(requestItem(info["request"] as? [String: Any], category: category))
        }
        guard action == UNNotificationDefaultActionIdentifier, info["request"] == nil,
              !requestCategories.contains(category), let chat = info["chatId"] as? String, !chat.isEmpty else { return nil }
        return .chat(chat)
    }

    nonisolated static func requestItem(_ request: [String: Any]?, category: String? = nil) -> String? {
        guard let notice = notice(request), category == nil || category == notice.category else { return nil }
        return notice.itemId
    }

    nonisolated static func notice(_ request: [String: Any]?) -> RequestNotice? {
        guard let request, let kind = request["kind"] as? String, let rowId = request["id"] as? String,
              let deviceId = request["deviceId"] as? String else { return nil }
        let prefix = kind + ":"
        guard rowId.hasPrefix(prefix) else { return nil }
        return RequestNotice(kind: kind, deviceId: deviceId, id: String(rowId.dropFirst(prefix.count)))
    }

    func shellReady() {
        guard let target = inbox.take(for: activeClient) else { return }
        let opened: Bool?
        switch target {
        case let .chat(id): opened = openChat?(id)
        case let .request(item): opened = openRequest?(item)
        case let .review(notice, intent):
            guard let client = activeClient else { return }
            opened = openReview?(notice, intent, client)
        }
        if opened != true { inbox.enqueue(target) }
    }
}

/// The registry prefixes the opaque request id once. Needs you adds the
/// holding device instead. APNs uses the first 64 bytes of the collapse id.
struct RequestNotice: Equatable {
    let kind: String
    let deviceId: String
    let id: String

    private static let deviceCharacters = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-")
    private static let idCharacters = deviceCharacters.union(CharacterSet(charactersIn: ".:@/"))

    init?(kind: String, deviceId: String, id: String) {
        guard kind == "agent" || kind == "mcp",
              !deviceId.isEmpty, deviceId.utf8.count <= 128, deviceId.unicodeScalars.allSatisfy(Self.deviceCharacters.contains),
              !id.isEmpty, kind.utf8.count + 1 + id.utf8.count <= 256, id.unicodeScalars.allSatisfy(Self.idCharacters.contains)
        else { return nil }
        self.kind = kind
        self.deviceId = deviceId
        self.id = id
    }

    init?(kind: NeedsYouKind, deviceId: String, id: String) {
        switch kind {
        case .agentRequest: self.init(kind: "agent", deviceId: deviceId, id: id)
        case .mcpRequest: self.init(kind: "mcp", deviceId: deviceId, id: id)
        default: return nil
        }
    }

    var category: String { kind == "agent" ? "WAVEX_AGENT_REQUEST" : "WAVEX_MCP_REQUEST" }
    var itemId: String { kind == "agent" ? "agent-request:\(deviceId):\(id)" : "mcp:\(deviceId):\(id)" }
    var collapseId: String { String("req-\(kind):\(id)".prefix(64)) }
}

/// A tap may precede the scene's first installation. Once installed, only
/// the same signed-in client may consume it or retire a delivered notice.
struct PushInbox {
    enum Target: Equatable {
        case chat(String)
        case request(String?)
        case review(RequestNotice, RequestIntent)
    }

    private var installed = false
    private weak var client: AnyObject?
    private var pending: Target?
    private var waiting: Set<String> = []

    mutating func bind(to client: AnyObject?) {
        if installed, let client, client === self.client { return }
        if installed || client == nil { pending = nil }
        waiting.removeAll()
        installed = true
        self.client = client
    }

    func shouldClearAfterSignOut(category: String) -> Bool {
        installed && client == nil && PushNotifications.requestCategories.contains(category)
    }

    mutating func enqueue(_ target: Target) {
        if !installed || client != nil { pending = target }
    }

    mutating func take(for client: AnyObject?) -> Target? {
        guard let client, client === self.client else { return nil }
        defer { pending = nil }
        return pending
    }

    mutating func update(_ notices: [RequestNotice]) -> Set<String> {
        let next = Set(notices.map(\.collapseId))
        let gone = waiting.subtracting(next)
        waiting = next
        return gone
    }
}
