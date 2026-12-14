import XCTest
@testable import Wavex

final class RemoteVoiceLifecycleTests: XCTestCase {
    @MainActor
    func testVoiceHeaderChangesWithTheChief() {
        let first = VoiceViewController.Row.hero(name: "Juno")
        XCTAssertNotEqual(first, VoiceViewController.Row.hero(name: "Atlas"))
        XCTAssertNotEqual(first, VoiceViewController.Row.hero(name: nil))
    }

    func testAgentRetryKeepsItsChosenComputerAndClient() {
        let owner = NSObject()
        let retry = VoiceRetry(owner: owner, host: "chosen", agent: "juno")
        XCTAssertTrue(retry.matches(owner: owner, host: "chosen", takesTargets: true))
        XCTAssertFalse(retry.matches(owner: owner, host: "preferred", takesTargets: true))
        XCTAssertFalse(retry.matches(owner: owner, host: "chosen", takesTargets: false))
        XCTAssertFalse(retry.matches(owner: NSObject(), host: "chosen", takesTargets: true))
        XCTAssertFalse(retry.matches(owner: nil, host: "chosen", takesTargets: true))
        XCTAssertTrue(VoiceRetry(owner: owner, host: "old", agent: nil).matches(owner: owner, host: "old", takesTargets: false))
    }

    func testCancelledContinuationIgnoresLateNativeSuccess() async {
        let slot = VoiceContinuation<String>()
        slot.finish(.failure(CancellationError()))
        do {
            let _: String = try await withCheckedThrowingContinuation { continuation in
                slot.install(continuation)
                slot.finish(.success("late offer"))
            }
            XCTFail("Cancelled negotiation must not produce an offer")
        } catch { XCTAssertTrue(error is CancellationError) }
    }

    func testNativeCompletionResumesOnlyOnce() async throws {
        let slot = VoiceContinuation<Int>()
        let value = try await withCheckedThrowingContinuation { continuation in
            slot.install(continuation)
            slot.finish(.success(1))
            slot.finish(.success(2))
            slot.finish(.failure(CancellationError()))
        }
        XCTAssertEqual(value, 1)
    }

    @MainActor
    func testClosedEndpointCannotReactivateOrProduceOffer() async {
        let peer = CodexVoicePeer()
        peer.close()
        peer.close()
        XCTAssertThrowsError(try peer.setMuted(false))
        do { _ = try await peer.offer(); XCTFail("Closed peer cannot negotiate") } catch {}
        do { try await peer.apply(answer: "late answer"); XCTFail("Closed peer cannot apply answer") } catch {}
    }

    @MainActor
    func testOrbFramesMatchTheDesktopArtworkBox() {
        for orb: VoiceOrb in [.idle, .connecting, .listening, .speaking, .working, .awaitingInput, .muted] {
            let renderer = OrbRenderer(preset: .hero, orb: orb)
            renderer.setAudioLevels(microphone: 0.4, speaker: 0.9)
            let frame = renderer.nextFrame(animating: true, reducedMotion: false)
            XCTAssertEqual(frame.size, 128)
            XCTAssertFalse(frame.dots.isEmpty)
            XCTAssertEqual(frame.dots.count % 5, 0)
            XCTAssertEqual(frame.lines.count % 7, 0)
            XCTAssertTrue((frame.dots + frame.lines).allSatisfy(\.isFinite))
        }
    }

    func testCaptionShowsTheTailAndVeilsNewWords() {
        let fader = CaptionFader(maxChars: 160)
        XCTAssertEqual(fader.frame(item: "a", text: "  short  ", reducedMotion: true).text, "short")
        let long = String(repeating: "a", count: 300) + " end"
        let frame = fader.frame(item: "b", text: long, reducedMotion: false)
        XCTAssertTrue(frame.text.hasPrefix("…"))
        XCTAssertTrue(frame.text.hasSuffix(" end"))
        XCTAssertLessThanOrEqual(frame.text.count, 161)
        XCTAssertTrue(frame.animating)
        XCTAssertEqual(frame.previous, "short")
        XCTAssertEqual(frame.spans.first?.alpha, 0)
    }

    @MainActor
    func testEveryEndReasonExplainsItself() {
        let reasons: [VoiceCallEnd] = [
            .microphoneDenied, .audioUnavailable, .runtimeMissing, .signInRequired, .usageUnavailable, .busy,
            .hostUnavailable, .hostIncompatible, .connectionLost, .updateHost, .calleeUnavailable, .other,
        ]
        for reason in reasons {
            XCTAssertFalse(RemoteVoiceController.message(for: reason, host: "Fedora").isEmpty)
            XCTAssertFalse(RemoteVoiceController.message(for: reason, host: "Fedora", callee: "Juno").isEmpty)
        }
    }

    @MainActor
    func testACallThatEndedOverAnAgentNamesWhatHelps() {
        XCTAssertTrue(RemoteVoiceController.message(for: .calleeUnavailable, host: "Fedora", callee: "Juno").hasPrefix("Juno "))
        XCTAssertTrue(RemoteVoiceController.message(for: .updateHost, host: "Fedora").contains("Fedora"))
        XCTAssertTrue(RemoteVoiceController.message(for: .updateHost, host: "Fedora").contains(voiceUpdateHostHint()))
        XCTAssertNil(RemoteVoiceController.remedy(for: .updateHost), "calling again can't update the voice device")
        XCTAssertEqual(RemoteVoiceController.remedy(for: .microphoneDenied), "Settings")
        XCTAssertEqual(RemoteVoiceController.remedy(for: .busy), "Retry")
        XCTAssertEqual(RemoteVoiceController.remedy(for: .other), "Retry")
    }
}
