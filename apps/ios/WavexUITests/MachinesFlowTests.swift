import XCTest

/// What the person does to their accounts and machines from Settings, on
/// the demo: integrations, a server added with a code, a sandbox stopped
/// and started again.
final class MachinesFlowTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// A fresh demo each time: what is changed here is written to the
    /// demo's workspace and would outlive the test.
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo", "-fast", "-fresh-demo", "-route", "more"]
        app.launch()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        return app
    }

    /// The Settings list: on an iPad it is not the first list on screen.
    private func settingsList(_ app: XCUIApplication) -> XCUIElement {
        let list = app.collectionViews.containing(NSPredicate(format: "identifier BEGINSWITH 'settings-'")).firstMatch
        return list.exists ? list : app.collectionViews.firstMatch
    }

    private func reach(_ element: XCUIElement, in list: XCUIElement) {
        for _ in 0..<16 where !(element.exists && element.isHittable) {
            let from = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            let to = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
            from.press(forDuration: 0.05, thenDragTo: to)
        }
    }

    private func says(_ cell: XCUIElement, _ text: String) -> Bool {
        guard cell.exists else { return false }
        if cell.label.contains(text) { return true }
        return cell.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch.exists
    }

    func testIntegrationsSayHowEachAppStands() {
        let app = launch()
        let row = app.cells["settings-integrations"]
        reach(row, in: settingsList(app))
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.tap()
        XCTAssertTrue(app.navigationBars["Integrations"].waitForExistence(timeout: 5))

        let outlook = app.cells["integration-outlook"]
        XCTAssertTrue(outlook.waitForExistence(timeout: 10))
        XCTAssertTrue(says(outlook, "Connected"), "Outlook is connected")
        let sharepoint = app.cells["integration-sharepoint"]
        XCTAssertTrue(sharepoint.exists)
        XCTAssertTrue(says(sharepoint, "Not connected"), "SharePoint is open to connect")
        let teams = app.cells["integration-teams"]
        XCTAssertTrue(teams.exists)
        XCTAssertTrue(says(teams, "No longer works"), "Teams broke and says so")
    }

    func testAddingAServerShowsTheLineToSignItInWith() {
        let app = launch()
        let add = app.cells["settings-devices:add-server"]
        reach(add, in: settingsList(app))
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        add.tap()
        let name = app.alerts.textFields.firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("lab")
        app.alerts.buttons["Get a code"].tap()

        let code = app.alerts["Sign in on the server"]
        XCTAssertTrue(code.waitForExistence(timeout: 10), "the code comes back to sign it in with")
        let line = code.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "wavex login --code ")).firstMatch
        XCTAssertTrue(line.exists, "as the line to run there")
        XCTAssertTrue(code.buttons["Copy the command"].exists)
        code.buttons["Done"].tap()
    }

    func testASandboxIsStoppedAndStartedFromItsRow() {
        let app = launch()
        let sandbox = app.cells["settings-device:sbx-quill"]
        reach(sandbox, in: settingsList(app))
        XCTAssertTrue(sandbox.waitForExistence(timeout: 5))

        // The row's menu asks the MacBook how the sandbox stands.
        sandbox.tap()
        let stop = app.buttons["Stop"]
        XCTAssertTrue(stop.waitForExistence(timeout: 10), "Quill's sandbox runs, so it can be stopped")
        stop.tap()

        sandbox.tap()
        let start = app.buttons["Start"]
        XCTAssertTrue(start.waitForExistence(timeout: 10), "stopped, it can be started again")
        start.tap()

        sandbox.tap()
        XCTAssertTrue(app.buttons["Stop"].waitForExistence(timeout: 10), "and it runs again")
    }
}
