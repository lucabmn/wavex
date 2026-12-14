package codes.wavex.android.core

import org.junit.Assert.assertEquals
import org.junit.Test

class LaunchPolicyTest {
    private fun options(debuggable: Boolean, demo: Boolean, reset: Boolean, route: String?) =
        launchOptions(
            debuggable = debuggable,
            demo = demo,
            flag = { if (it == "signedout") reset else true },
            text = { if (it == "route") route else "fixture" },
        )

    @Test
    fun releaseIgnoresAutomationEvenWithAChatRoute() {
        assertEquals(LaunchOptions(), options(false, false, true, "chat:example"))
    }

    @Test
    fun releaseDemoOnlyReadsItsNavigationTarget() {
        val result = launchOptions(
            debuggable = false,
            demo = true,
            flag = { error("Unexpected flag: $it") },
            text = { assertEquals("route", it); "agents" },
        )
        assertEquals(LaunchOptions(demo = true, route = "agents"), result)
    }

    @Test
    fun debugKeepsAutomationAndTheStandaloneReset() {
        assertEquals(
            LaunchOptions(
                fast = true, longReply = true, big = true, huge = true, noProjects = true,
                route = "chat:example", companion = "fixture", terminalDemo = true, cloud = true,
                wallpaper = "fixture", wallpaperEffect = "fixture", voicePreview = true,
                voiceStage = true, remoteVoice = true, voiceSelfTest = true,
                noRelayLayer = true, sendOnOpen = "fixture",
            ),
            options(true, false, false, "chat:example"),
        )
        assertEquals(true, options(true, false, true, null).signedOut)
    }

    @Test
    fun neitherExplicitNorImplicitDebugDemoCanResetTheAccount() {
        for ((demo, route) in listOf(true to null, true to "agents", false to "agents")) {
            val result = options(true, demo, true, route)
            assertEquals(true, result.demo)
            assertEquals(false, result.signedOut)
            assertEquals(route, result.route)
        }
    }
}
