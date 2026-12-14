import XCTest
@testable import Wavex

final class TeamTranscriptTests: XCTestCase {
    func testDelayedActionsRequireTheSameSignedInClient() {
        let client = NSObject()
        XCTAssertTrue(TeamLabels.sameClient(client, active: client))
        XCTAssertFalse(TeamLabels.sameClient(client, active: NSObject()))
        XCTAssertFalse(TeamLabels.sameClient(client, active: nil))
        XCTAssertFalse(TeamLabels.sameClient(nil, active: nil))
    }

    func testRevokedChatsHideTheirLoadedTranscriptWhileReadOnlyChatsStayVisible() {
        XCTAssertTrue(TeamLabels.transcriptVisible(org: nil, current: nil, reason: nil))
        XCTAssertTrue(TeamLabels.transcriptVisible(org: "org", current: "org", reason: nil))
        XCTAssertTrue(TeamLabels.transcriptVisible(org: "org", current: "org", reason: .startedByAgent))
        XCTAssertTrue(TeamLabels.transcriptVisible(org: "org", current: "org", reason: .agentArchived))
        XCTAssertFalse(TeamLabels.transcriptVisible(org: "org", current: "org", reason: .noRight))
        XCTAssertFalse(TeamLabels.transcriptVisible(org: "org", current: nil, reason: nil))
        XCTAssertFalse(TeamLabels.transcriptVisible(org: "org", current: "other", reason: nil))
    }
}
