import UIKit
import XCTest
@testable import Wavex

final class CompactSessionTests: XCTestCase {
    @MainActor private final class Session: UIViewController, SplitSession {
        var relocating = false
        var isCompanion = false
        var draft = ""
        var closed = false

        override func didMove(toParent parent: UIViewController?) {
            super.didMove(toParent: parent)
            if parent == nil, !relocating { closed = true }
        }
    }

    @MainActor private final class Shell {
        let tabs = UITabBarController()
        let chats = UINavigationController(rootViewController: UIViewController())
        let agents = UINavigationController(rootViewController: UIViewController())
        let settings = UINavigationController(rootViewController: UIViewController())
        lazy var route = CompactSessionRoute<Session>(tabs: tabs, chats: chats, agents: agents)

        init() {
            tabs.setViewControllers([agents, chats, settings], animated: false)
        }
    }

    @MainActor
    func testAgentSessionRoundTripKeepsItsDraftBackStackAndOtherTab() throws {
        let shell = Shell()
        let old = Session()
        shell.chats.pushViewController(old, animated: false)
        let agent = UIViewController()
        let main = Session()
        main.draft = "unfinished"
        shell.agents.pushViewController(agent, animated: false)
        shell.agents.pushViewController(main, animated: false)
        shell.tabs.selectedViewController = shell.agents

        let moved = try XCTUnwrap(shell.route.release())
        XCTAssertTrue(moved.session === main)
        XCTAssertTrue(main.relocating)
        XCTAssertFalse(main.closed)
        XCTAssertTrue(shell.agents.topViewController === agent)
        XCTAssertTrue(shell.chats.topViewController === old)
        shell.route.adopt(moved.session)
        XCTAssertTrue(shell.tabs.selectedViewController === shell.agents)
        XCTAssertTrue(shell.agents.topViewController === main)
        XCTAssertFalse(main.relocating)
        XCTAssertEqual(main.draft, "unfinished")
        shell.agents.popViewController(animated: false)
        XCTAssertTrue(shell.agents.topViewController === agent)
        XCTAssertNil(shell.route.release(), "Closing the agent chat must not revive Chats")
        XCTAssertTrue(shell.chats.topViewController === old)
    }

    @MainActor
    func testNearestMainSessionMovesWithItsInspectorContent() throws {
        let shell = Shell()
        shell.tabs.selectedViewController = shell.chats
        let parent = Session()
        let child = Session()
        let side = Session()
        side.isCompanion = true
        for vc in [parent, child, side] { shell.chats.pushViewController(vc, animated: false) }
        let moved = try XCTUnwrap(shell.route.release())
        XCTAssertTrue(moved.session === child)
        XCTAssertTrue(shell.chats.topViewController === parent)
        XCTAssertEqual(moved.companions.count, 1)
        XCTAssertTrue(moved.companions.first === side)
        XCTAssertFalse(side.closed)
        XCTAssertTrue(side.relocating)
    }

    @MainActor
    func testInspectorCanReopenATranscriptThatClosesOnRemoval() throws {
        let shell = Shell()
        shell.tabs.selectedViewController = shell.agents
        let main = Session()
        let transcript = UIViewController()
        let replacement = UIViewController()
        shell.agents.pushViewController(main, animated: false)
        shell.agents.pushViewController(transcript, animated: false)
        let moved = try XCTUnwrap(shell.route.release { page in
            XCTAssertTrue(page === transcript)
            XCTAssertNil(page.parent)
            return replacement
        })
        XCTAssertTrue(moved.session === main)
        XCTAssertTrue(moved.companions.first === replacement)
    }

    @MainActor
    func testSettingsAndAnAgentPageDoNotBorrowHiddenChats() {
        let shell = Shell()
        let old = Session()
        shell.chats.pushViewController(old, animated: false)
        let page = UIViewController()
        shell.agents.pushViewController(page, animated: false)
        for tab in [shell.settings, shell.agents] {
            shell.tabs.selectedViewController = tab
            XCTAssertNil(shell.route.release())
            XCTAssertTrue(shell.tabs.selectedViewController === tab)
            XCTAssertTrue(shell.agents.topViewController === page)
            XCTAssertTrue(shell.chats.topViewController === old)
        }
    }

    @MainActor
    func testDifferentSplitSessionReturnsToChatsWithoutReplacingAgentPage() throws {
        let shell = Shell()
        shell.tabs.selectedViewController = shell.agents
        let agent = UIViewController()
        shell.agents.pushViewController(agent, animated: false)
        shell.agents.pushViewController(Session(), animated: false)
        let released = try XCTUnwrap(shell.route.release())
        let replacement = Session()
        shell.route.adopt(replacement)
        XCTAssertFalse(replacement === released.session)
        XCTAssertTrue(shell.tabs.selectedViewController === shell.chats)
        XCTAssertTrue(shell.chats.topViewController === replacement)
        XCTAssertTrue(shell.agents.topViewController === agent)
    }
}
