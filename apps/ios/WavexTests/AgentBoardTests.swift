import XCTest
@testable import Wavex

final class AgentBoardTests: XCTestCase {
    func testDetailBoardFiltersThenSortsEachLane() {
        func task(_ id: String, _ rank: String?, _ activity: Int64 = 0, lane: TaskLane = .doing) -> AgentTask {
            AgentTask(chatId: id, title: id, lane: lane, pickedLane: nil, rank: rank, assignedByChatId: nil,
                      assignedByAgentId: nil, assignedByAgentName: nil, needs: nil, asks: false,
                      indicator: .idle, createdAtMs: 0, lastActivityMs: activity)
        }
        let tasks = [
            task("moved", "t"), task("other", "a", lane: .done),
            task("older", nil, 1), task("first", "n"), task("latest", nil, 9),
        ]
        XCTAssertEqual(AgentEdits.boardLane(tasks, lane: .doing).map(\.chatId), ["first", "moved", "latest", "older"])
        XCTAssertEqual(AgentEdits.boardLane(tasks, lane: .done).map(\.chatId), ["other"])
    }
}
