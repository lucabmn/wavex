package codes.wavex.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.wavex_core.HarnessInfo
import uniffi.wavex_core.IntegrationApp
import uniffi.wavex_core.IntegrationState
import uniffi.wavex_core.McpRequestDetail
import uniffi.wavex_core.McpServerKind
import uniffi.wavex_core.SandboxAction
import uniffi.wavex_core.SandboxRunState

class MachinesTest {
    private fun detail(
        kind: McpServerKind? = McpServerKind.LOCAL,
        command: String? = "npx",
        args: List<String> = listOf("-y", "@sentry/mcp-server@latest", "--host=sentry.io"),
        commandLine: String? = "npx -y @sentry/mcp-server@latest --host=sentry.io",
        url: String? = null,
        server: String? = null,
        enabled: Boolean? = null,
    ) = McpRequestDetail(
        kind = kind, name = "Sentry", preset = null, url = url, authKind = "OAuth", command = command, args = args,
        commandLine = commandLine, accountLabel = "Support", server = server, enabled = enabled,
        reason = "To read the crash reports.", chatId = "chat-scout", chatTitle = "Scout",
    )

    private fun harness(modes: List<String>) = HarnessInfo(
        id = "codex", label = "Codex", supportsSteering = true, steeringMode = "step-boundary", reasoningLevels = emptyList(),
        installed = true, enabled = true, offered = true, midTurnSteering = true, accessModes = modes,
    )

    private fun app(state: IntegrationState, connection: String? = "ca_1") =
        IntegrationApp(id = "outlook", name = "Outlook", state = state, connectionId = connection)

    @Test
    fun decision_keeps_the_whole_address_authentication_and_change() {
        val url = "https://example.test/" + "path/".repeat(150)
        val remote = detail(kind = McpServerKind.REMOTE, command = null, args = emptyList(), commandLine = null, url = url)
        val facts = requestMcpFacts(remote, "Desk").toMap()
        assertEquals(url, facts["Address"])
        assertEquals("OAuth", facts["Authentication"])
        val instructions = "line ".repeat(1000) + "last"
        assertEquals("old → $instructions", requestLineValue(uniffi.wavex_core.RequestLine(field = "instructions", before = "old", value = instructions)))
    }

    @Test
    fun a_local_servers_request_shows_all_it_says_and_where_it_runs() {
        val local = detail()
        val facts = McpRequestText.facts(local, "MacBook")
        assertEquals(
            listOf("Kind" to "Program on that computer", "Name" to "Sentry", "Account" to "Support", "Computer" to "MacBook", "Asked in" to "Scout"),
            facts,
        )
        assertTrue(McpRequestText.runsCommand(local))
        assertTrue(McpRequestText.runsNote("MacBook").startsWith("If you approve, MacBook starts this program"))
        // A remote server starts nothing there.
        val remote = detail(kind = McpServerKind.REMOTE, command = null, args = emptyList(), commandLine = null, url = "https://mcp.example.com/mcp")
        assertFalse(McpRequestText.runsCommand(remote))
        assertTrue(McpRequestText.facts(remote, null).contains("Address" to "https://mcp.example.com/mcp"))
        // A switch names the server and what it does to it.
        val off = detail(kind = null, command = null, args = emptyList(), commandLine = null, server = "github", enabled = false)
        assertTrue(McpRequestText.facts(off, null).containsAll(listOf("Server" to "github", "Change" to "Turn off")))
        assertFalse(McpRequestText.runsCommand(null))
    }

    @Test
    fun only_the_access_levels_a_harness_honours_are_offered() {
        assertEquals(ACCESS_MODES, offeredAccess(null))
        assertEquals(ACCESS_MODES, offeredAccess(harness(emptyList())))
        assertEquals(listOf("supervised", "full-access"), offeredAccess(harness(listOf("full-access", "supervised"))).map { it.wire })
    }

    @Test
    fun an_integration_says_how_it_stands_and_what_can_be_done() {
        assertEquals("Connected", IntegrationText.state(app(IntegrationState.CONNECTED), connecting = false))
        assertEquals("Not connected", IntegrationText.state(app(IntegrationState.NOT_CONNECTED, null), connecting = false))
        assertEquals("No longer works: connect it again", IntegrationText.state(app(IntegrationState.BROKEN), connecting = false))
        assertEquals("Waiting for you to finish signing in", IntegrationText.state(app(IntegrationState.NOT_CONNECTED, null), connecting = true))
        assertEquals("Connect", IntegrationText.action(IntegrationState.NOT_CONNECTED))
        assertEquals("Connect again", IntegrationText.action(IntegrationState.BROKEN))
        assertEquals(null, IntegrationText.action(IntegrationState.CONNECTED))
        assertTrue(IntegrationText.canDisconnect(app(IntegrationState.CONNECTED)))
        assertTrue(IntegrationText.canDisconnect(app(IntegrationState.BROKEN)))
        assertFalse(IntegrationText.canDisconnect(app(IntegrationState.PENDING)))
        assertFalse(IntegrationText.canDisconnect(app(IntegrationState.CONNECTED, null)))
        assertEquals("Outlook", IntegrationText.summary(listOf(app(IntegrationState.CONNECTED))))
        assertEquals("One needs connecting again", IntegrationText.summary(listOf(app(IntegrationState.BROKEN))))
        assertEquals("Accounts in other services", IntegrationText.summary(null))
    }

    @Test
    fun a_sandbox_offers_what_fits_how_it_stands() {
        assertEquals(listOf(SandboxAction.STOP), DeviceActionText.actions(SandboxRunState.RUNNING))
        assertEquals(listOf(SandboxAction.START), DeviceActionText.actions(SandboxRunState.STOPPED))
        assertEquals(listOf(SandboxAction.RETRY), DeviceActionText.actions(SandboxRunState.FAILED))
        assertTrue(DeviceActionText.actions(SandboxRunState.CREATING).isEmpty())
        assertEquals("Try again", DeviceActionText.label(SandboxAction.RETRY))
    }

    @Test
    fun a_server_is_signed_in_with_a_line_and_removed_with_its_agents_named() {
        assertEquals("wavex login --code ABCD-EFGH", DeviceActionText.loginLine("ABCD-EFGH"))
        assertEquals("The code works once and runs out in 10 minutes.", DeviceActionText.expires(600_000, 0))
        assertEquals("The code works once and runs out in 1 minute.", DeviceActionText.expires(20_000, 0))
        assertTrue(DeviceActionText.removeBody(emptyList()).startsWith("It is signed out"))
        assertTrue(DeviceActionText.removeBody(listOf("Otto")).contains("Otto lives on it and needs another computer"))
        assertTrue(DeviceActionText.removeBody(listOf("Otto", "Quill", "Scout")).contains("Otto, Quill, and Scout live on it"))
    }

    @Test
    fun the_agents_tab_counts_only_what_is_urgent() {
        assertNull(PhoneTabText.badge(0))
        assertEquals("3", PhoneTabText.badge(3))
        assertEquals("99+", PhoneTabText.badge(120))
        assertEquals("Agents", PhoneTabText.agentsDescription(0))
        assertEquals("Agents, 2 need you", PhoneTabText.agentsDescription(2))
    }
}
