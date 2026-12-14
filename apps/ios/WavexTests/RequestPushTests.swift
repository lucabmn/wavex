import UserNotifications
import XCTest
@testable import Wavex

final class RequestPushTests: XCTestCase {
    func testOnlyWaitingCardsOfThisClientKeepProblems() {
        let old = RequestActivity()
        old.refreshing = true
        old.problems["mcp:a:1"] = "old"
        let current = RequestActivity()
        old.problems["mcp:a:1"] = "late"
        XCTAssertFalse(current.refreshing)
        XCTAssertTrue(current.problems.isEmpty)
        current.problems = ["mcp:a:1": "a", "mcp:b:1": "b"]
        current.retainProblems(for: ["mcp:b:1"])
        XCTAssertEqual(current.problems, ["mcp:b:1": "b"])
        current.retainProblems(for: [])
        XCTAssertTrue(current.problems.isEmpty)
    }

    private let mcp = ["kind": "mcp", "id": "mcp:m1", "deviceId": "dev-mac"]
    private let agent = ["kind": "agent", "id": "agent:q1", "deviceId": "dev-mac"]

    func testRealRowIdsOpenTheCorrespondingDeviceCards() {
        XCTAssertEqual(PushNotifications.requestItem(mcp), "mcp:dev-mac:m1")
        XCTAssertEqual(PushNotifications.requestItem(agent), "agent-request:dev-mac:q1")
        XCTAssertEqual(PushNotifications.requestItem(["kind": "agent", "id": "agent:a:b", "deviceId": "dev-2"]),
                       "agent-request:dev-2:a:b")
    }

    func testMissingEmptyInvalidAndContradictoryFieldsNeverNameACard() {
        XCTAssertNil(PushNotifications.requestItem(nil))
        for key in ["kind", "id", "deviceId"] {
            var request: [String: Any] = agent
            let invalid: [Any?] = [nil, "", " ", 12]
            for value in invalid {
                request[key] = value
                XCTAssertNil(PushNotifications.requestItem(request))
            }
        }
        for id in ["q1", "agent:", "agent: ", "mcp:q1", "agent:q 1", "agent:q1\n", "agent:" + String(repeating: "a", count: 251)] {
            XCTAssertNil(PushNotifications.requestItem(["kind": "agent", "id": id, "deviceId": "dev-mac"]))
        }
        XCTAssertNil(PushNotifications.requestItem(["kind": "later", "id": "later:q1", "deviceId": "dev-mac"]))
        XCTAssertNil(PushNotifications.requestItem(["kind": "mcp", "id": "mcp:m1", "deviceId": "dev:mac"]))
    }

    func testOnlyViewAndTheDefaultTapOpenAnOrdinaryCard() {
        XCTAssertEqual(PushNotifications.requestCategories, ["WAVEX_MCP_REQUEST", "WAVEX_AGENT_REQUEST"])
        var info: [AnyHashable: Any] = ["category": "request", "request": agent]
        let category = "WAVEX_AGENT_REQUEST"
        let tap = UNNotificationDefaultActionIdentifier
        for action in [tap, PushNotifications.viewRequestAction] {
            XCTAssertEqual(PushNotifications.target(info, category: category, action: action), .request("agent-request:dev-mac:q1"))
        }
        for action in [UNNotificationDismissActionIdentifier, "APPROVE", ""] {
            XCTAssertNil(PushNotifications.target(info, category: category, action: action))
        }
        XCTAssertEqual(PushNotifications.target(info, category: "WAVEX_MCP_REQUEST", action: tap), .request(nil))
        info["chatId"] = "other"
        XCTAssertEqual(PushNotifications.target(info, category: category, action: tap), .request(nil))
        info["category"] = nil
        XCTAssertNil(PushNotifications.target(info, category: category, action: tap))
        XCTAssertEqual(PushNotifications.target(["chatId": "chat"], category: "", action: tap), .chat("chat"))
    }

    func testBothKindsOfferAuthenticatedForegroundReviewAndKeepView() {
        let categories = PushNotifications.categories()
        XCTAssertEqual(Set(categories.map(\.identifier)), Set(PushNotifications.requestCategories))
        for category in categories {
            XCTAssertEqual(category.actions.map(\.identifier), ["WAVEX_APPROVE_REQUEST", "WAVEX_DECLINE_REQUEST", "WAVEX_VIEW_REQUEST"])
            for action in category.actions.prefix(2) {
                XCTAssertTrue(action.options.contains([.foreground, .authenticationRequired]))
            }
        }
    }

    func testDecisionRequiresExactCategoryAndCarriesOnlyLocatorAndIntent() throws {
        for request in [mcp, agent] {
            let notice = try XCTUnwrap(PushNotifications.notice(request))
            for intent in [RequestIntent.approve, .decline] {
                var forged = request
                forged["command"] = "spoof"
                let info: [AnyHashable: Any] = ["category": "request", "request": forged, "approve": false]
                let action = intent.rawValue
                XCTAssertEqual(PushNotifications.target(info, category: notice.category, action: action), .review(notice, intent))
                for category in ["", request == mcp ? "WAVEX_AGENT_REQUEST" : "WAVEX_MCP_REQUEST"] {
                    XCTAssertNil(PushNotifications.target(info, category: category, action: action))
                }
                var mixed = info
                mixed["chatId"] = "other"
                XCTAssertNil(PushNotifications.target(mixed, category: notice.category, action: action))
                XCTAssertNil(PushNotifications.target(["category": "request"], category: notice.category, action: action))
            }
        }
    }

    func testColdDecisionCannotFollowAnAccountSwitch() throws {
        let first = NSObject(), next = NSObject()
        let target = PushInbox.Target.review(try XCTUnwrap(PushNotifications.notice(agent)), .decline)
        var inbox = PushInbox()
        inbox.enqueue(target)
        inbox.bind(to: first)
        XCTAssertEqual(inbox.take(for: first), target)
        XCTAssertNil(inbox.take(for: first))
        inbox.enqueue(target)
        inbox.bind(to: next)
        XCTAssertNil(inbox.take(for: next))
    }

    func testUnverifiedDeletionNeverPromisesFolderRetention() {
        let note = RequestReviewText.deletionNote(verified: false)
        XCTAssertFalse(note.contains("folder stays"))
        XCTAssertTrue(note.contains("Cloud"))
        XCTAssertTrue(note.contains("files"))
        XCTAssertEqual(RequestReviewText.deletionNote(verified: true), AgentLabels.deleteRequestNote)
        XCTAssertTrue(AgentLabels.deleteRequestNote.contains("permanently"))
        XCTAssertFalse(AgentLabels.deleteRequestNote.contains("folder stays"))
        XCTAssertFalse(AgentEdits.canApproveDeletion(nil))
        XCTAssertFalse(AgentEdits.canApproveDeletion(.unknown))
    }

    func testCloudConsentIsSpecificAndDraftCannotGrantApps() {
        var form = AgentForm()
        form.place = .cloud
        form.homeDeviceId = "desk"
        form.apps = ["mail"]
        let draft = form.draft(making: false, appsListed: ["mail"], serversListed: nil)
        XCTAssertNil(draft.allowedIntegrations)
        XCTAssertEqual(draft.homeDeviceId, "desk")
        XCTAssertTrue(AgentEdits.cloudWarning(.setUp)?.contains("credits") == true)
        XCTAssertTrue(AgentEdits.cloudWarning(.startFresh)?.contains("permanently") == true)
        XCTAssertNil(AgentEdits.cloudWarning(.retry))
        XCTAssertTrue(AgentEdits.cloudDelete.contains("permanently"))
        XCTAssertTrue(AgentEdits.cloudArchive.contains("keeps"))
        XCTAssertTrue(AgentEdits.cloudCreate.contains("credits"))
        let offer = CloudAgentOffer(home: "desk", cost: "1 credit per minute", models: [
            CloudAgentModel(harness: "codex", id: "nova", label: "Nova", reasoningLevels: [])
        ])
        XCTAssertTrue(form.canSaveCloud(offer))
        form.homeDeviceId = "other"
        XCTAssertFalse(form.canSaveCloud(offer))
        form.homeDeviceId = "desk"
        form.harness = "codex"
        form.model = "local"
        XCTAssertFalse(form.canSaveCloud(offer))
        form.model = "nova"
        XCTAssertTrue(form.canSaveCloud(offer))
        XCTAssertFalse(form.canSaveCloud(nil))
    }

    func testAuthenticationAndWholeAddressAreVisibleTogether() {
        let address = "https://example.test/" + String(repeating: "path/", count: 100)
        let detail = McpRequestDetail(kind: .remote, name: "Notes", preset: nil, url: address, authKind: "OAuth",
                                      command: nil, args: [], commandLine: nil, accountLabel: nil, server: nil,
                                      enabled: nil, reason: nil, chatId: nil, chatTitle: nil)
        let facts = Dictionary(uniqueKeysWithValues: McpRequestText.facts(detail, deviceName: "Desk"))
        XCTAssertEqual(facts["Address"], address)
        XCTAssertEqual(facts["Authentication"], "OAuth")
    }

    func testOnlyPreviouslySeenRequestsAreRemovedWithTheirRegistryPrefix() throws {
        let client = NSObject()
        var inbox = PushInbox()
        inbox.bind(to: client)
        let a = try XCTUnwrap(RequestNotice(kind: .agentRequest, deviceId: "dev-mac", id: "q1"))
        let m = try XCTUnwrap(RequestNotice(kind: .mcpRequest, deviceId: "dev-mac", id: "q1"))
        XCTAssertNil(RequestNotice(kind: .integrationRequest, deviceId: "dev-mac", id: "q1"))
        XCTAssertNil(RequestNotice(kind: .mcpRequest, deviceId: "dev-mac", id: ""))
        XCTAssertTrue(inbox.update([]).isEmpty)
        XCTAssertTrue(inbox.update([a, m]).isEmpty)
        XCTAssertEqual(inbox.update([m]), ["req-agent:q1"])
        XCTAssertTrue(inbox.update([m]).isEmpty)
        XCTAssertEqual(inbox.update([]), ["req-mcp:q1"])
    }

    func testSharedAndTruncatedCollapseIdsWaitForTheLastCard() throws {
        let client = NSObject()
        var inbox = PushInbox()
        inbox.bind(to: client)
        let prefix = String(repeating: "x", count: 54)
        let a = try XCTUnwrap(RequestNotice(kind: .agentRequest, deviceId: "one", id: prefix + "1"))
        let b = try XCTUnwrap(RequestNotice(kind: .agentRequest, deviceId: "two", id: prefix + "2"))
        XCTAssertTrue(inbox.update([a, b]).isEmpty)
        XCTAssertTrue(inbox.update([b]).isEmpty)
        XCTAssertEqual(inbox.update([]), ["req-agent:" + prefix])
    }

    func testColdTapSurvivesOnlyTheInitialSignedInShellAndIsConsumedOnce() {
        let client = NSObject()
        var inbox = PushInbox()
        inbox.enqueue(.request("mcp:dev-mac:m1"))
        inbox.bind(to: client)
        XCTAssertEqual(inbox.take(for: client), .request("mcp:dev-mac:m1"))
        XCTAssertNil(inbox.take(for: client))
        inbox.enqueue(.request(nil))
        XCTAssertEqual(inbox.take(for: client), .request(nil))
    }

    func testSignOutCleanupSkipsOtherNotificationsAndLateResultsAfterSignIn() {
        let client = NSObject()
        var inbox = PushInbox()
        inbox.bind(to: client)
        XCTAssertFalse(inbox.shouldClearAfterSignOut(category: "WAVEX_AGENT_REQUEST"))
        inbox.bind(to: nil)
        XCTAssertTrue(inbox.shouldClearAfterSignOut(category: "WAVEX_AGENT_REQUEST"))
        XCTAssertTrue(inbox.shouldClearAfterSignOut(category: "WAVEX_MCP_REQUEST"))
        XCTAssertFalse(inbox.shouldClearAfterSignOut(category: ""))
        inbox.bind(to: client)
        XCTAssertFalse(inbox.shouldClearAfterSignOut(category: "WAVEX_MCP_REQUEST"))
        withExtendedLifetime(client) {}
    }

    func testSignOutAccountReplacementAndSignedOutLaunchDiscardPendingRoutesAndHistory() throws {
        let first = NSObject()
        let next = NSObject()
        let waiting = try XCTUnwrap(RequestNotice(kind: .agentRequest, deviceId: "dev-mac", id: "q1"))
        for signOut in [true, false] {
            var inbox = PushInbox()
            inbox.bind(to: first)
            XCTAssertTrue(inbox.update([waiting]).isEmpty)
            inbox.enqueue(.request(waiting.itemId))
            if signOut { inbox.bind(to: nil) }
            inbox.bind(to: next)
            XCTAssertNil(inbox.take(for: next))
            XCTAssertTrue(inbox.update([]).isEmpty)
        }

        var inbox = PushInbox()
        inbox.enqueue(.request(waiting.itemId))
        inbox.bind(to: nil)
        inbox.enqueue(.chat("old"))
        inbox.bind(to: next)
        XCTAssertNil(inbox.take(for: next))
        inbox.enqueue(.request(waiting.itemId))
        XCTAssertNil(inbox.take(for: first))
    }
}

final class ReleaseNewsTests: XCTestCase {
    func testOnlyReturningAccountsOnAnIdleLaunchGetNews() {
        for mask in 0..<32 {
            let show = ReleaseNews.shouldOffer(onboarded: mask & 1 != 0, seen: mask & 2 != 0,
                                               demo: mask & 4 != 0, routed: mask & 8 != 0, busy: mask & 16 != 0)
            XCTAssertEqual(show, mask == 1)
        }
    }

    @MainActor
    func testShowingNewsOnlyMarksItOnceAndNeverOpensADestination() {
        let news = ReleaseNewsController()
        var shown = 0
        news.onShown = { shown += 1 }
        news.onOpen = { _ in XCTFail("Opening news must not navigate") }
        news.loadViewIfNeeded()
        XCTAssertEqual(shown, 0)
        news.viewDidAppear(false)
        news.viewDidAppear(false)
        XCTAssertEqual(shown, 1)
        XCTAssertEqual(ReleaseNews.allCases.map { $0.action }, ["Open Agents", "Open Settings"])
    }

    func testSeparateAccountsAndDestinations() {
        XCTAssertNotEqual(ReleaseNews.key("a"), ReleaseNews.key("b"))
        XCTAssertEqual(ReleaseNews.key("a"), "news.3.0:a")
        XCTAssertEqual(ReleaseNews.allCases, [.agents, .settings])
        XCTAssertEqual(ReleaseNews.agents.title, "Agents and team")
        XCTAssertEqual(ReleaseNews.settings.title, "Voice and devices")
        XCTAssertEqual(AgentEdits.boardTitle, "Board")
        XCTAssertEqual(AgentEdits.continueMenu, "Archive main chat and continue")
        XCTAssertEqual(AgentEdits.continueAction, "Archive and continue")
    }
}
