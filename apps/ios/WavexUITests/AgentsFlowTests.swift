import XCTest

final class AgentsFlowTests: XCTestCase {
    private static let ledgerRequest = "agents-need:agent-request:dev-mac:req-ledger"

    override func setUp() {
        continueAfterFailure = false
    }

    /// A fresh demo each time: approving a request and moving a computer's
    /// placement are written to the demo's workspace and would outlive the test.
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

    /// Scrolls `list` in small steps until `element` can be touched; small,
    /// so the row above the one looked for is still on screen to compare with.
    private func reach(_ element: XCUIElement, in list: XCUIElement, back: Bool = false) {
        for _ in 0..<16 where !(element.exists && element.isHittable) {
            let from = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: back ? 0.4 : 0.7))
            let to = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: back ? 0.7 : 0.4))
            from.press(forDuration: 0.05, thenDragTo: to)
        }
    }

    private func agentRow(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.cells["agents-agent:\(id)"]
    }

    /// The row of an agent known by name only: one a request just made has
    /// an id of its own making.
    private func agentRow(_ app: XCUIApplication, named name: String) -> XCUIElement {
        let rows = app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'agents-agent:'"))
        let says = NSPredicate(format: "label CONTAINS %@", name)
        let own = rows.matching(says).firstMatch
        return own.exists ? own : rows.containing(says).firstMatch
    }

    /// The Settings list: on an iPad it is not the first list on screen.
    private func settingsList(_ app: XCUIApplication) -> XCUIElement {
        let list = app.collectionViews.containing(NSPredicate(format: "identifier BEGINSWITH 'settings-'")).firstMatch
        return list.exists ? list : app.collectionViews.firstMatch
    }

    private func heading(_ app: XCUIApplication, _ title: String) -> XCUIElement {
        app.collectionViews["agents-list"].staticTexts.matching(NSPredicate(format: "label ==[c] %@", title)).firstMatch
    }

    private func openLedgerRequest(_ app: XCUIApplication) {
        openAgents(app)
        let need = app.cells[Self.ledgerRequest]
        XCTAssertTrue(need.waitForExistence(timeout: 10), "Juno's request for a new agent waits under Needs you")
        need.tap()
        XCTAssertTrue(app.navigationBars["Request"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.cells["request-header"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.cells["request-approve"].exists)
        XCTAssertTrue(app.cells["request-decline"].exists)
    }

    private func backToAgents(_ app: XCUIApplication) {
        app.navigationBars["Request"].buttons.element(boundBy: 0).tap()
        XCTAssertTrue(app.navigationBars["Agents"].waitForExistence(timeout: 5))
    }

    func testAnAccountWithoutAgentsSaysWhereAgentsAreMade() {
        let app = launch(["-no-projects"])
        openAgents(app)
        XCTAssertTrue(app.staticTexts["No agents yet"].waitForExistence(timeout: 5), "this demo workspace has no agents")
        XCTAssertFalse(app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'agents-'")).firstMatch.exists)
    }

    func testAgentsAreListedByGroupWithTheChiefFirst() {
        let app = launch()
        openAgents(app)
        let list = app.collectionViews["agents-list"]
        XCTAssertTrue(list.waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["No agents yet"].exists)
        XCTAssertTrue(app.cells[Self.ledgerRequest].waitForExistence(timeout: 10), "what needs the person heads the page")

        // Chief, then each group in turn, then the agent in no group.
        let order = ["juno", "scout", "quill", "otto", "penny"]
        var above: XCUIElement?
        for id in order {
            let row = agentRow(app, id)
            reach(row, in: list)
            XCTAssertTrue(row.waitForExistence(timeout: 5), id)
            if let above {
                XCTAssertTrue(above.exists, "\(id) follows the row before it")
                XCTAssertLessThan(above.frame.minY, row.frame.minY, "\(id) comes after the row before it")
            }
            above = row
        }
        reach(agentRow(app, "juno"), in: list, back: true)
        XCTAssertTrue(agentRow(app, "juno").staticTexts["Chief"].exists || heading(app, "Chief").exists, "the chief is marked")
        for title in ["Product", "Operations"] {
            let header = heading(app, title)
            reach(header, in: list)
            XCTAssertTrue(header.exists, "\(title) heads its agents")
        }
    }

    func testAnAgentShowsItsTasks() {
        let app = launch()
        openAgents(app)
        let list = app.collectionViews["agents-list"]
        let scout = agentRow(app, "scout")
        reach(scout, in: list)
        XCTAssertTrue(scout.waitForExistence(timeout: 5))
        scout.tap()
        XCTAssertTrue(app.navigationBars["Scout"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.cells["agent-header"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.cells["agent-main"].exists, "the main chat is one tap away")
        let working = app.cells["agent-task:chat-task-pricing"]
        let done = app.cells["agent-task:chat-task-support"]
        XCTAssertTrue(working.waitForExistence(timeout: 5), "the task Scout is on")
        XCTAssertTrue(done.exists, "and the one it finished")
        XCTAssertLessThan(working.frame.minY, done.frame.minY, "what is being done comes before what is done")
        XCTAssertTrue(app.textFields["agent-message"].exists)
        // The demo has no voice device: the page says so instead of offering a call.
        XCTAssertFalse(app.cells["agent-call"].exists)
        XCTAssertTrue(app.cells["agent-no-call"].exists)
        working.tap()
        XCTAssertTrue(app.scrollViews["transcript"].waitForExistence(timeout: 10), "a task opens its chat")
    }

    func testOfflineNotificationCannotConfirmTheDemoCardInMemory() {
        let app = launch(["-network-offline", "-review-demo", "agent"])
        XCTAssertTrue(app.navigationBars.buttons["Check again"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.cells["request-confirm"].exists)
        XCTAssertFalse(app.cells["request-header"].exists)
    }

    func testNotificationApprovalWaitsForExplicitConfirmation() {
        let app = launch(["-review-demo", "agent"])
        let confirm = app.cells["request-confirm"]
        XCTAssertTrue(app.cells["request-header"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.cells["request-result"].exists)
        XCTAssertFalse(app.cells["request-decline"].exists)
        reach(confirm, in: app.collectionViews["request-review"])
        XCTAssertTrue(confirm.label.contains("Confirm approval"))
        confirm.tap()
        XCTAssertTrue(app.cells["request-result"].waitForExistence(timeout: 10))
        XCTAssertFalse(confirm.exists)
    }

    func testNotificationDeclineShowsTheProgramAndCanBeCancelled() {
        let app = launch(["-review-demo", "mcp"])
        let page = app.collectionViews["request-review"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        let command = app.textViews["request-command-text"]
        reach(command, in: page)
        XCTAssertEqual(command.value as? String, "npx -y @sentry/mcp-server@latest --host=sentry.io")
        let confirm = app.cells["request-confirm"]
        reach(confirm, in: page)
        XCTAssertTrue(confirm.label.contains("Confirm decline"))
        XCTAssertFalse(app.cells["request-approve"].exists)
        app.navigationBars.buttons["Close"].tap()
        openAgents(app)
        XCTAssertTrue(app.cells[Self.sentryRequest].waitForExistence(timeout: 10))
    }

    func testApprovingARequestAddsTheAgent() {
        let app = launch()
        openLedgerRequest(app)
        app.cells["request-approve"].tap()
        XCTAssertTrue(app.cells["request-result"].waitForExistence(timeout: 10), "the page says what came of the answer")
        XCTAssertTrue(app.cells["request-approve"].waitForNonExistence(timeout: 5), "an answered request can't be answered again")
        backToAgents(app)
        XCTAssertTrue(app.cells[Self.ledgerRequest].waitForNonExistence(timeout: 5), "the request no longer waits")
        let list = app.collectionViews["agents-list"]
        var ledger = agentRow(app, named: "Ledger")
        for _ in 0..<8 where !ledger.exists {
            list.swipeUp(velocity: .slow)
            ledger = agentRow(app, named: "Ledger")
        }
        XCTAssertTrue(ledger.exists, "the new agent is on the team")
    }

    func testDecliningARequestTakesItOffTheList() {
        let app = launch()
        openLedgerRequest(app)
        app.cells["request-decline"].tap()
        XCTAssertTrue(app.cells["request-result"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.cells["request-decline"].waitForNonExistence(timeout: 5))
        backToAgents(app)
        XCTAssertTrue(app.cells[Self.ledgerRequest].waitForNonExistence(timeout: 5), "the request no longer waits")
        let list = app.collectionViews["agents-list"]
        // The person's own agents end where the team's begin, however many
        // rows that is: scrolled to in steps, not by a fixed number of swipes.
        reach(agentRow(app, "penny"), in: list)
        XCTAssertFalse(agentRow(app, named: "Ledger").exists, "declined: no agent was made")
        let team = app.cells.matching(NSPredicate(format: "identifier BEGINSWITH 'agents-team:'")).firstMatch
        reach(team, in: list)
        XCTAssertTrue(team.exists, "the list did reach the end of the person's own agents")
        XCTAssertFalse(agentRow(app, named: "Ledger").exists, "declined: no agent was made")
    }

    func testSettingsListsThisPhoneAmongTheDevices() {
        let app = launch(["-route", "more"])
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        let own = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "This device")).firstMatch
        for _ in 0..<6 where !own.exists { app.swipeUp() }
        XCTAssertTrue(own.exists, "the device tree lists phones too")
    }

    func testDevicesShowASandboxUnderItsComputerAndTheServer() {
        let app = launch(["-route", "more"])
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        let list = settingsList(app)
        let server = app.cells["settings-device:srv-4f7k2m"]
        reach(server, in: list)
        XCTAssertTrue(server.waitForExistence(timeout: 5), "the server is one of the computers")
        XCTAssertTrue(says(server, "Server"), "and says it is a server")

        let sandbox = app.cells["settings-device:sbx-quill"]
        let mac = app.cells["settings-device:dev-mac"]
        reach(sandbox, in: list)
        XCTAssertTrue(sandbox.waitForExistence(timeout: 5), "Quill's sandbox is listed")
        XCTAssertTrue(says(sandbox, "Sandbox"))
        XCTAssertTrue(mac.exists, "right under the computer that keeps it")
        XCTAssertLessThan(mac.frame.minY, sandbox.frame.minY)
        XCTAssertLessThan(sandbox.frame.minY - mac.frame.maxY, 4, "no other device comes between them")
    }

    func testAComputersPlacementCanBeChanged() {
        let app = launch(["-route", "more"])
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        let list = settingsList(app)
        let mac = app.cells["settings-device:dev-mac"]
        reach(mac, in: list)
        XCTAssertTrue(mac.waitForExistence(timeout: 5))
        XCTAssertTrue(says(mac, "New agents: Normal"), "the MacBook starts as any other computer")
        // The row's pop-up menu; its choices carry a line under the name.
        mac.tap()
        let rarely = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Rarely'")).firstMatch
        XCTAssertTrue(rarely.waitForExistence(timeout: 5), "the choices for where new agents go")
        rarely.tap()
        let changed = NSPredicate { _, _ in self.says(mac, "New agents: Rarely") }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        XCTAssertFalse(says(app.cells["settings-device:sbx-quill"], "New agents"), "a sandbox takes no agents by placement")
    }

    // MARK: Changing agents

    private static let sentryRequest = "agents-need:mcp:dev-mac:req-sentry"

    private func openAgent(_ app: XCUIApplication, _ id: String, named name: String) {
        openAgents(app)
        let list = app.collectionViews["agents-list"]
        let row = agentRow(app, id)
        reach(row, in: list)
        XCTAssertTrue(row.waitForExistence(timeout: 5), id)
        row.tap()
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5))
    }

    /// Empties a text field the keyboard is on, then types `text`.
    private func replace(_ field: XCUIElement, with text: String) {
        field.tap()
        let old = (field.value as? String) ?? ""
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: old.count) + text)
    }

    func testDemoCannotBookAPrivateMachine() {
        let app = launch()
        openAgents(app)
        app.buttons["agents-new"].tap()
        let editor = app.scrollViews["agent-editor"]
        XCTAssertTrue(editor.waitForExistence(timeout: 5))
        let place = app.buttons["agent-edit-place"]
        reach(place, in: editor)
        place.tap()
        let cloud = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'In the cloud'")).firstMatch
        XCTAssertTrue(cloud.waitForExistence(timeout: 5))
        XCTAssertFalse(cloud.isEnabled)
        XCTAssertFalse(app.alerts["Create a Cloud agent?"].exists)
    }

    func testAnAgentIsMadeOnlyWithAName() {
        let app = launch()
        openAgents(app)
        app.buttons["agents-new"].tap()
        XCTAssertTrue(app.navigationBars["New agent"].waitForExistence(timeout: 5))
        let save = app.buttons["agent-edit-save"]
        save.tap()
        XCTAssertTrue(app.staticTexts["agent-edit-name-error"].waitForExistence(timeout: 5), "an agent needs a name")
        XCTAssertTrue(app.navigationBars["New agent"].exists, "nothing was made")

        let name = app.textFields["agent-edit-name"]
        name.tap()
        name.typeText("Ledger")
        XCTAssertTrue(app.staticTexts["agent-edit-name-error"].waitForNonExistence(timeout: 5))
        save.tap()
        XCTAssertTrue(app.navigationBars["Ledger"].waitForExistence(timeout: 10), "the new agent's page opens")
        XCTAssertTrue(app.cells["agent-header"].exists)
        app.navigationBars["Ledger"].buttons.element(boundBy: 0).tap()
        XCTAssertTrue(app.navigationBars["Agents"].waitForExistence(timeout: 5))
        let list = app.collectionViews["agents-list"]
        var ledger = agentRow(app, named: "Ledger")
        for _ in 0..<8 where !ledger.exists {
            list.swipeUp(velocity: .slow)
            ledger = agentRow(app, named: "Ledger")
        }
        XCTAssertTrue(ledger.exists, "it is one of the person's agents")
    }

    func testAnAgentIsChanged() {
        let app = launch()
        openAgent(app, "scout", named: "Scout")
        app.buttons["agent-edit-open"].tap()
        XCTAssertTrue(app.navigationBars["Edit agent"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["agent-edit-where"].exists, "where it runs is only read once it is made")
        let role = app.textFields["agent-edit-role"]
        XCTAssertEqual(role.value as? String, "Research")
        replace(role, with: "Market research")
        app.buttons["agent-edit-save"].tap()
        XCTAssertTrue(app.navigationBars["Edit agent"].waitForNonExistence(timeout: 5))
        let header = app.cells["agent-header"]
        let changed = NSPredicate { _, _ in self.says(header, "Market research") }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
    }

    func testAnAgentIsArchivedAndBroughtBack() {
        let app = launch()
        openAgent(app, "penny", named: "Penny")
        app.buttons["agent-menu"].tap()
        let archive = app.buttons["Archive"]
        XCTAssertTrue(archive.waitForExistence(timeout: 5))
        archive.tap()
        let confirm = app.alerts.buttons["Archive"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), "archiving is asked first")
        XCTAssertTrue(app.alerts.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "bring it back")).firstMatch.exists)
        confirm.tap()
        let header = app.cells["agent-header"]
        let archived = NSPredicate { _, _ in self.says(header, "Archived") }
        expectation(for: archived, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        XCTAssertFalse(app.cells["agent-new-task"].exists, "an archived agent takes no task")

        app.navigationBars["Penny"].buttons.element(boundBy: 0).tap()
        XCTAssertTrue(app.navigationBars["Agents"].waitForExistence(timeout: 5))
        let list = app.collectionViews["agents-list"]
        let restore = app.buttons["agents-restore-penny"]
        reach(restore, in: list)
        XCTAssertTrue(restore.waitForExistence(timeout: 5), "it waits under Archived")
        XCTAssertTrue(heading(app, "Archived").exists)
        restore.tap()
        XCTAssertTrue(restore.waitForNonExistence(timeout: 5), "brought back")
        XCTAssertTrue(agentRow(app, "penny").waitForExistence(timeout: 5), "and listed with the others")
    }

    func testAGroupIsMade() {
        let app = launch()
        openAgents(app)
        app.buttons["agents-groups"].tap()
        XCTAssertTrue(app.navigationBars["Groups"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Product"].waitForExistence(timeout: 5), "the groups there are")
        app.cells["groups-add"].tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("Research")
        app.alerts.buttons["Add"].tap()
        XCTAssertTrue(app.collectionViews["groups-list"].staticTexts["Research"].waitForExistence(timeout: 5), "the new group is listed")
    }

    func testATaskIsHandedToAnAgent() {
        let app = launch()
        openAgent(app, "scout", named: "Scout")
        let new = app.cells["agent-new-task"]
        XCTAssertTrue(new.waitForExistence(timeout: 5))
        new.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("Draft the FAQ")
        app.alerts.buttons["Create task"].tap()
        XCTAssertTrue(app.scrollViews["transcript"].waitForExistence(timeout: 10), "the task opens as a chat of its own")
    }

    func testAnMcpRequestWaitsUnderNeedsYou() {
        let app = launch()
        openAgents(app)
        let need = app.cells[Self.sentryRequest]
        XCTAssertTrue(need.waitForExistence(timeout: 10), "Scout's request to add Sentry waits under Needs you")
        XCTAssertTrue(says(need, "Sentry"), "it names the server")
        XCTAssertTrue(says(need, "Scout"), "and who asked")
        need.tap()
        XCTAssertTrue(app.navigationBars["Request"].waitForExistence(timeout: 5))
        // Sentry here is a program the MacBook would start: its whole command
        // comes first, the answer only under it.
        let page = app.collectionViews.firstMatch
        let command = app.cells["request-command"]
        reach(command, in: page)
        XCTAssertTrue(command.waitForExistence(timeout: 5), "the command is shown")
        let text = app.textViews["request-command-text"]
        XCTAssertTrue((text.value as? String ?? "").contains("npx -y @sentry/mcp-server@latest --host=sentry.io"), "all of it")
        let runs = app.cells["request-runs"]
        reach(runs, in: page)
        XCTAssertTrue(runs.exists, "with where and as whom it runs")
        let approve = app.cells["request-approve"]
        reach(approve, in: page)
        XCTAssertTrue(approve.waitForExistence(timeout: 5))
        if command.exists { XCTAssertLessThan(command.frame.maxY, approve.frame.minY, "approve sits under the command") }
        reach(app.cells["request-decline"], in: page)
        app.cells["request-decline"].tap()
        XCTAssertTrue(app.cells["request-result"].waitForExistence(timeout: 10))
        backToAgents(app)
        XCTAssertTrue(app.cells[Self.sentryRequest].waitForNonExistence(timeout: 5), "answered: it no longer waits")
    }

    /// Whether a list row says `text`, in its own label or a label inside it.
    private func says(_ cell: XCUIElement, _ text: String) -> Bool {
        guard cell.exists else { return false }
        if cell.label.contains(text) { return true }
        return cell.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch.exists
    }
}
