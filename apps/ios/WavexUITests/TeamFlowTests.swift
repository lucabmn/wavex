import XCTest

/// The team a person is a member of, as the Agents page shows it: the demo's
/// "Harbor Studio" shares Marlow, which this member may use, Pike, which they
/// may only see, Sable, whose machine isn't heard from, and Finch, which they
/// keep and which was archived.
final class TeamFlowTests: XCTestCase {
    private static let marlow = "agents-team:org-harbor:team-marlow"
    private static let pike = "agents-team:org-harbor:team-pike"
    private static let sable = "agents-team:org-harbor:team-sable"
    private static let finch = "agents-team:org-harbor:team-finch"
    private static let ownChat = "team-agent-chat:team-chat-notes"
    private static let startedChat = "team-agent-chat:team-chat-changes"
    private static let handbookChat = "team-agent-chat:team-chat-handbook"

    override func setUp() {
        continueAfterFailure = false
    }

    /// A fresh demo each time: a consent given or a chat started is written
    /// to the demo's team and would outlive the test.
    private func launch(_ args: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo", "-fast", "-fresh-demo"] + args
        app.launch()
        return app
    }

    private func openAgents(_ app: XCUIApplication) {
        let button = app.buttons.matching(NSPredicate(format: "identifier IN {'bottom-agents', 'sidebar-agents'}")).firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        button.tap()
        XCTAssertTrue(app.navigationBars["Agents"].waitForExistence(timeout: 5))
    }

    /// Scrolls `list` in small steps until `element` can be touched. The
    /// team comes after the person's own agents, wherever those end.
    private func reach(_ element: XCUIElement, in list: XCUIElement) {
        for _ in 0..<24 where !(element.exists && element.isHittable) {
            let from = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            let to = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
            from.press(forDuration: 0.05, thenDragTo: to)
        }
    }

    /// Whether a list row says `text`, in its own label or a label inside it.
    private func says(_ cell: XCUIElement, _ text: String) -> Bool {
        guard cell.exists else { return false }
        if cell.label.contains(text) { return true }
        return cell.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch.exists
    }

    private func openTeamAgent(_ app: XCUIApplication, row id: String, named name: String) {
        openAgents(app)
        let list = app.collectionViews["agents-list"]
        XCTAssertTrue(list.waitForExistence(timeout: 5))
        let row = app.cells[id]
        reach(row, in: list)
        XCTAssertTrue(row.waitForExistence(timeout: 10), "\(name) is one of the team's agents")
        row.tap()
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5))
        XCTAssertTrue(app.cells["team-agent-header"].waitForExistence(timeout: 5))
    }

    private func openTeamChat(_ app: XCUIApplication, _ id: String, agent: String = TeamFlowTests.marlow, named name: String = "Marlow") {
        openTeamAgent(app, row: agent, named: name)
        let chat = app.cells[id]
        reach(chat, in: app.collectionViews["team-agent-list"])
        XCTAssertTrue(chat.waitForExistence(timeout: 5))
        chat.tap()
        XCTAssertTrue(app.scrollViews["transcript"].waitForExistence(timeout: 10), "a team's chat opens like any other")
    }

    func testTheTeamHasASectionOfItsOwn() {
        let app = launch()
        openAgents(app)
        let list = app.collectionViews["agents-list"]
        XCTAssertTrue(list.waitForExistence(timeout: 5))
        let marlow = app.cells[Self.marlow]
        let pike = app.cells[Self.pike]
        reach(pike, in: list)
        XCTAssertTrue(pike.waitForExistence(timeout: 10), "the agent the member may only see is listed too")
        XCTAssertTrue(marlow.exists, "next to the one they may use")
        let heading = list.staticTexts.matching(NSPredicate(format: "label ==[c] %@", "Harbor Studio")).firstMatch
        XCTAssertTrue(heading.exists, "the team's name heads its agents")
        XCTAssertLessThan(heading.frame.minY, min(marlow.frame.minY, pike.frame.minY))
        XCTAssertTrue(says(marlow, "Release notes"), "an agent says what it is for")
        XCTAssertTrue(says(pike, "View only"), "and whether it can only be looked at")
        XCTAssertFalse(says(marlow, "Not reachable"), "a machine heard from is not called away")

        let sable = app.cells[Self.sable]
        reach(sable, in: list)
        XCTAssertTrue(sable.waitForExistence(timeout: 5), "the agent whose machine is away is listed")
        XCTAssertTrue(says(sable, "Not reachable"), "and says its machine isn't reachable")
        let finch = app.cells[Self.finch]
        reach(finch, in: list)
        XCTAssertTrue(finch.waitForExistence(timeout: 5), "an archived agent is shown to who keeps it")
        XCTAssertTrue(says(finch, "Archived"))

        // A team's agents are never among the person's own.
        let own = app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'agents-agent:'"))
        XCTAssertFalse(own.matching(NSPredicate(format: "identifier CONTAINS 'team-'")).firstMatch.exists)
        XCTAssertFalse(own.containing(NSPredicate(format: "label CONTAINS 'Marlow'")).firstMatch.exists)
    }

    func testAnAccountWithoutATeamHasNoTeamSection() {
        let app = launch(["-no-projects"])
        openAgents(app)
        XCTAssertTrue(app.staticTexts["No agents yet"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'agents-team'")).firstMatch.exists)
    }

    func testATeamAgentShowsTheMembersChatsAndTakesNoCall() {
        let app = launch()
        openTeamAgent(app, row: Self.marlow, named: "Marlow")
        XCTAssertTrue(app.cells["team-agent-start"].exists, "a member who may use the agent can start a chat")
        XCTAssertFalse(app.cells["team-agent-no-chat"].exists)
        // Nothing of what an own agent's page offers beyond that.
        XCTAssertFalse(app.cells["agent-call"].exists, "a team's agent takes no calls")
        XCTAssertFalse(app.cells["agent-main"].exists)
        XCTAssertFalse(app.textFields["agent-message"].exists)

        let own = app.cells[Self.ownChat]
        let started = app.cells[Self.startedChat]
        XCTAssertTrue(own.waitForExistence(timeout: 5), "the member's own chat")
        XCTAssertTrue(started.exists, "and the one the agent started from it")
        XCTAssertLessThan(own.frame.minY, started.frame.minY, "a started chat sits under the chat it came from")
        XCTAssertTrue(says(started, "Read only"))

        let page = app.collectionViews["team-agent-list"]
        let toggle = app.switches["team-agent-consent-toggle"]
        reach(toggle, in: page)
        XCTAssertTrue(toggle.exists, "whether the agent may read the member's connected accounts")
        XCTAssertEqual(toggle.value as? String, "1", "the demo's member said yes")
        let consent = app.cells["team-agent-consent"]
        XCTAssertTrue(says(consent, "github, linear"), "the switch names the apps the yes is for")
        XCTAssertFalse(says(consent, "notion"), "and not the one given since")
        let newApps = app.cells["team-agent-apps-new"]
        reach(newApps, in: page)
        XCTAssertTrue(newApps.exists, "an app given since the yes is asked about apart")
        XCTAssertTrue(says(newApps, "New since you agreed"))
        XCTAssertTrue(says(newApps, "notion"))
        XCTAssertTrue(app.buttons["team-agent-allow-apps"].exists)
        XCTAssertFalse(app.cells["team-agent-apps"].exists, "the switch already names the apps")
    }

    func testAllowingTheNewAppsAddsThemToTheYes() {
        let app = launch()
        openTeamAgent(app, row: Self.marlow, named: "Marlow")
        let page = app.collectionViews["team-agent-list"]
        let allow = app.buttons["team-agent-allow-apps"]
        reach(allow, in: page)
        XCTAssertTrue(allow.waitForExistence(timeout: 5))
        allow.tap()
        XCTAssertTrue(app.cells["team-agent-apps-new"].waitForNonExistence(timeout: 10), "nothing new is left to allow")
        let consent = app.cells["team-agent-consent"]
        reach(consent, in: page)
        XCTAssertTrue(says(consent, "github, linear, notion"), "the yes is now for all three")
        XCTAssertEqual(app.switches["team-agent-consent-toggle"].value as? String, "1")
    }

    func testTakingTheYesBackTakesAllOfItBack() {
        let app = launch()
        openTeamAgent(app, row: Self.marlow, named: "Marlow")
        let page = app.collectionViews["team-agent-list"]
        let toggle = app.switches["team-agent-consent-toggle"]
        reach(toggle, in: page)
        XCTAssertTrue(toggle.waitForExistence(timeout: 5))
        toggle.tap()
        let off = NSPredicate(format: "value == '0'")
        expectation(for: off, evaluatedWith: toggle)
        waitForExpectations(timeout: 10)
        XCTAssertFalse(app.cells["team-agent-apps-new"].exists, "with no yes, nothing is new since it")
        XCTAssertTrue(says(app.cells["team-agent-consent"], "github, linear, notion"), "off, the switch names what a yes would be for")

        // The first yes again is for exactly the apps shown.
        toggle.tap()
        let on = NSPredicate(format: "value == '1'")
        expectation(for: on, evaluatedWith: toggle)
        waitForExpectations(timeout: 10)
        XCTAssertFalse(app.cells["team-agent-apps-new"].exists)
        XCTAssertTrue(says(app.cells["team-agent-consent"], "github, linear, notion"))
    }

    func testAnAgentWhoseMachineIsAwaySaysSo() {
        let app = launch()
        openTeamAgent(app, row: Self.sable, named: "Sable")
        XCTAssertTrue(says(app.cells["team-agent-header"], "Not reachable"))
        XCTAssertTrue(app.cells["team-agent-start"].exists, "a machine away takes no right away: a chat can still be started")
    }

    func testAnArchivedAgentKeepsItsChatsToRead() {
        let app = launch()
        openTeamAgent(app, row: Self.finch, named: "Finch")
        XCTAssertTrue(says(app.cells["team-agent-header"], "Archived"))
        XCTAssertFalse(app.cells["team-agent-start"].exists, "no chat is started with an archived agent")
        let note = app.cells["team-agent-no-chat"]
        XCTAssertTrue(note.exists)
        XCTAssertTrue(says(note, "archived"), "the page says why")
        let chat = app.cells[Self.handbookChat]
        reach(chat, in: app.collectionViews["team-agent-list"])
        XCTAssertTrue(chat.waitForExistence(timeout: 5), "the chat from before it was archived stays")
        XCTAssertTrue(says(chat, "Read only"))
        XCTAssertFalse(app.switches["team-agent-consent-toggle"].exists, "an archived agent is asked no yes")

        chat.tap()
        XCTAssertTrue(app.scrollViews["transcript"].waitForExistence(timeout: 10))
        let readOnly = app.staticTexts["team-read-only"]
        XCTAssertTrue(readOnly.waitForExistence(timeout: 5), "the page says why there is nothing to write in")
        XCTAssertTrue(readOnly.label.contains("archived"))
        XCTAssertFalse(app.textViews["composer-input"].exists)
    }

    func testTheMembersOwnTeamChatCanBeWrittenInButTakesNoAttachment() {
        let app = launch()
        openTeamChat(app, Self.ownChat)
        XCTAssertTrue(app.textViews["composer-input"].waitForExistence(timeout: 5), "the member writes in their own chat")
        XCTAssertFalse(app.buttons["composer-attach"].exists, "a team's chat takes no attachments")
        XCTAssertFalse(app.buttons["session-companions"].exists, "and has no side chats or terminals")
        XCTAssertFalse(app.staticTexts["team-read-only"].exists)
        XCTAssertTrue(app.buttons["session-menu"].exists)
    }

    func testAChatTheAgentStartedIsOnlyRead() {
        let app = launch()
        openTeamChat(app, Self.startedChat)
        let readOnly = app.staticTexts["team-read-only"]
        XCTAssertTrue(readOnly.waitForExistence(timeout: 5), "the page says why there is nothing to write in")
        XCTAssertTrue(readOnly.label.contains("started this chat"))
        XCTAssertFalse(app.textViews["composer-input"].exists)
        XCTAssertFalse(app.buttons["composer-attach"].exists)
        XCTAssertFalse(app.buttons["session-companions"].exists)
    }

    func testAnAgentTheMemberMayOnlySeeOffersNoChat() {
        let app = launch()
        openTeamAgent(app, row: Self.pike, named: "Pike")
        XCTAssertTrue(app.cells["team-agent-no-chat"].exists, "the page says who can give the right")
        XCTAssertFalse(app.cells["team-agent-start"].exists)
        XCTAssertFalse(app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'team-agent-chat:'")).firstMatch.exists)
        XCTAssertFalse(app.switches["team-agent-consent-toggle"].exists, "consent is only asked for an agent the member may use")
        let apps = app.cells["team-agent-apps"]
        reach(apps, in: app.collectionViews["team-agent-list"])
        XCTAssertTrue(apps.exists, "which apps it may read is told to everyone it is shown to")
        XCTAssertTrue(says(apps, "None"))
    }
}
