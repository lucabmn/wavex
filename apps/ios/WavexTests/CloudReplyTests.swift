import XCTest
@testable import Wavex

final class CloudReplyTests: XCTestCase {
    @MainActor
    func testAccountReplyOnlyUpdatesItsOriginalClient() {
        let owner = NSObject()
        let current: [String: [CloudAccountInfo]] = ["other": []]
        let reply = CloudStore.updatedAccounts(current, provider: "one", rows: [], owner: owner, active: owner)
        XCTAssertEqual(reply?.keys.sorted(), ["one", "other"])
        XCTAssertNil(CloudStore.updatedAccounts(current, provider: "one", rows: [], owner: owner, active: NSObject()))
        XCTAssertNil(CloudStore.updatedAccounts(current, provider: "one", rows: [], owner: owner, active: nil))
    }
}
