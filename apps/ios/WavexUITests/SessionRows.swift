import XCTest

extension XCUIApplication {
    /// The list that holds the sessions: the only one on a phone, the
    /// sidebar beside a transcript on an iPad.
    var sessionsList: XCUIElement {
        let rows = NSPredicate(format: "identifier BEGINSWITH 'session-' OR identifier BEGINSWITH 'section-'")
        let list = collectionViews.containing(rows).firstMatch
        return list.exists ? list : collectionViews.firstMatch
    }

    /// Scrolls the sessions list until `element` can be touched. The demo's
    /// list runs past the screen, and what sits below the fold moves
    /// whenever the demo gains a chat: nothing there has a place to count on.
    func reach(_ element: XCUIElement, down: Bool = true) {
        for step in 0..<20 where !(element.exists && element.isHittable) {
            let list = sessionsList
            if (step < 10) == down { list.swipeUp(velocity: .slow) } else { list.swipeDown(velocity: .slow) }
        }
    }

    /// A session's row, scrolled into reach.
    @discardableResult
    func sessionRow(_ chatId: String, down: Bool = true, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let cell = cells["session-\(chatId)"].firstMatch
        _ = collectionViews.firstMatch.waitForExistence(timeout: 10)
        reach(cell, down: down)
        XCTAssertTrue(cell.waitForExistence(timeout: 5), "session \(chatId)", file: file, line: line)
        return cell
    }
}
