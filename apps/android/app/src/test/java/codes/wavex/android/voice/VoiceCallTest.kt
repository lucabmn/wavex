package codes.wavex.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.wavex_core.AgentMood
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentStatus
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.VoiceCallEnd

class VoiceCallTest {
    @Test
    fun agentRetryKeepsItsChosenComputerAndClient() {
        val owner = Any()
        val retry = VoiceRetry(owner, "chosen", "juno")
        assertTrue(retry.matches(owner, "chosen", true))
        assertTrue(!retry.matches(owner, "preferred", true))
        assertTrue(!retry.matches(owner, "chosen", false))
        assertTrue(!retry.matches(Any(), "chosen", true))
        assertTrue(!retry.matches(null, "chosen", true))
        assertTrue(VoiceRetry(owner, "old", null).matches(owner, "old", false))
    }

    private fun agent(name: String) = AgentView(
        id = name.lowercase(), name = name, emoji = null, image = null, hue = "blue", role = null,
        groupId = null, groupName = null, chief = true, homeDeviceId = "mac", homeDeviceName = "Studio",
        runDeviceId = "mac", place = AgentPlace.HOST, mainChatId = null, archived = false, createdAtMs = 0,
        mood = AgentMood.IDLE, status = AgentStatus.IDLE, offline = false, asleepUntilMs = null,
        needsCount = 0u, workingCount = 0u, openTasks = 0u, tasks = emptyList(),
    )

    /** Its wording ends in a hint the core holds, and a JVM test has no core library to ask. */
    private val worded = VoiceCallEnd.entries - VoiceCallEnd.UPDATE_HOST

    @Test
    fun everyEndReasonExplainsItself() {
        for (reason in worded) {
            assertTrue(reason.name, VoiceController.message(reason, "Fedora").isNotBlank())
            assertTrue(reason.name, VoiceController.message(reason, "Fedora", "Juno").isNotBlank())
        }
    }

    @Test
    fun aCallThatEndedOverAnAgentNamesIt() {
        assertEquals("Juno can't be called right now.", VoiceController.message(VoiceCallEnd.CALLEE_UNAVAILABLE, "Fedora", "Juno"))
        assertEquals("That agent can't be called right now.", VoiceController.message(VoiceCallEnd.CALLEE_UNAVAILABLE, "Fedora"))
        assertTrue(VoiceController.message(VoiceCallEnd.MICROPHONE_DENIED, "Fedora", "Juno").endsWith("talk with Juno."))
        assertTrue(VoiceController.message(VoiceCallEnd.MICROPHONE_DENIED, "Fedora").endsWith("talk with Codex."))
    }

    @Test
    fun callingAgainIsOfferedOnlyWhereItCanHelp() {
        assertEquals("Settings", VoiceController.remedy(VoiceCallEnd.MICROPHONE_DENIED))
        assertEquals("Retry", VoiceController.remedy(VoiceCallEnd.BUSY))
        assertEquals("Retry", VoiceController.remedy(VoiceCallEnd.CALLEE_UNAVAILABLE))
        assertEquals("Retry", VoiceController.remedy(VoiceCallEnd.OTHER))
        for (reason in listOf(VoiceCallEnd.UPDATE_HOST, VoiceCallEnd.HOST_INCOMPATIBLE, VoiceCallEnd.RUNTIME_MISSING)) {
            assertNull(reason.name, VoiceController.remedy(reason))
        }
        assertNull(VoiceNotice(VoiceCallEnd.UPDATE_HOST, "").action)
    }

    @Test
    fun theEntryNamesWhoAnswers() {
        assertEquals("Talk to Codex", VoiceController.entryTitle(null))
        assertEquals("Talk to Juno", VoiceController.entryTitle(agent("Juno")))
    }

    @Test
    fun aCallSaysWhoItWaitsFor() {
        assertEquals("Calling Juno…", VoiceSnapshot(live = true, hostName = "Fedora", callee = agent("Juno")).statusText)
        assertEquals("Calling Fedora…", VoiceSnapshot(live = true, hostName = "Fedora").statusText)
        assertEquals("Juno", VoiceSnapshot(callee = agent("Juno")).calleeName)
        assertEquals("Codex", VoiceSnapshot().calleeName)
    }
}
