package codes.wavex.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.wavex_core.AgentChangeKind
import uniffi.wavex_core.AgentGroupView
import uniffi.wavex_core.AgentMood
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentStatus
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.AgentsView
import uniffi.wavex_core.ComputerNode
import uniffi.wavex_core.DeviceKind
import uniffi.wavex_core.DeviceNode
import uniffi.wavex_core.DevicePlacement
import uniffi.wavex_core.DeviceTree
import uniffi.wavex_core.McpChangeKind
import uniffi.wavex_core.NeedsYouItem
import uniffi.wavex_core.NeedsYouKind
import uniffi.wavex_core.RequestLine
import uniffi.wavex_core.RequestOutcome
import uniffi.wavex_core.RequestStatus
import uniffi.wavex_core.RequestView

class AgentsTest {
    @Test
    fun onlyWaitingCardsOfThisClientKeepProblems() {
        val old = codes.wavex.android.core.RequestActivity()
        old.refreshing = true
        old.problems.value = mapOf("mcp:a:1" to "old")
        val current = codes.wavex.android.core.RequestActivity()
        old.problems.value = mapOf("mcp:a:1" to "late")
        assertEquals(false, current.refreshing)
        assertEquals(emptyMap<String, String>(), current.problems.value)
        current.problems.value = mapOf("mcp:a:1" to "a", "mcp:b:1" to "b")
        current.retainProblems(setOf("mcp:b:1"))
        assertEquals(mapOf("mcp:b:1" to "b"), current.problems.value)
        current.retainProblems(emptySet())
        assertEquals(emptyMap<String, String>(), current.problems.value)
    }

    private fun agent(id: String, chief: Boolean = false, place: AgentPlace = AgentPlace.HOST, home: String? = "Studio") = AgentView(
        id = id, name = id, emoji = null, image = null, hue = "blue", role = null,
        groupId = null, groupName = null, chief = chief, homeDeviceId = "mac", homeDeviceName = home,
        runDeviceId = "mac", place = place, mainChatId = null, archived = false, createdAtMs = 0,
        mood = AgentMood.IDLE, status = AgentStatus.IDLE, offline = false, asleepUntilMs = null,
        needsCount = 0u, workingCount = 0u, openTasks = 0u, tasks = emptyList(),
    )

    private fun group(id: String, name: String, vararg agents: String) =
        AgentGroupView(id = id, name = name, hue = null, leadAgentId = null, agentIds = agents.toList())

    private fun request(change: AgentChangeKind? = null, app: String? = null, appName: String? = null) = RequestView(
        id = "r1", deviceId = "mac", deviceName = "Studio", change = change, targetAgentId = null,
        app = app, appName = appName, tool = null, lines = emptyList(),
    )

    private fun needs(
        kind: NeedsYouKind,
        chat: String? = "c1",
        note: String? = null,
        request: RequestView? = null,
        agentName: String? = null,
        main: Boolean = false,
    ) = NeedsYouItem(
        id = "n1", kind = kind, title = "Scout", note = note, chatId = chat, agentId = null, agentName = agentName,
        main = main, indicator = null, atMs = 0, urgent = true, request = request,
    )

    private fun device(id: String, kind: DeviceKind = DeviceKind.COMPUTER) = DeviceNode(
        id = id, name = id, platform = "macos", kind = kind, online = true, lastSeenMs = null, isSelf = false,
        version = null, placement = DevicePlacement.NORMAL, canPlace = kind == DeviceKind.COMPUTER,
        parentDeviceId = null, agentIds = emptyList(),
    )

    @Test
    fun deviceMenusKeepTheirTargetWhenRowsMove() {
        val server = device("a", DeviceKind.SERVER)
        val sandbox = device("child", DeviceKind.SANDBOX).copy(parentDeviceId = "a")
        val key = deviceActionKey(server)
        assertEquals(key, deviceActionKey(server.copy(name = "New name", online = false)))
        assertEquals(false, key == deviceActionKey(server.copy(id = "b")))
        assertEquals(false, key == deviceActionKey(server.copy(kind = DeviceKind.COMPUTER)))
        assertEquals(false, deviceActionKey(sandbox) == deviceActionKey(sandbox.copy(parentDeviceId = "b")))
    }

    @Test
    fun the_chief_leads_then_the_groups_then_the_rest() {
        val view = AgentsView(
            agents = listOf(agent("ada"), agent("boss", chief = true), agent("cy"), agent("dee")),
            archived = emptyList(),
            groups = listOf(group("g1", "Research", "cy", "boss", "gone"), group("g2", "Empty")),
            chiefId = "boss",
        )
        val sections = agentSections(view)
        assertEquals(listOf("Chief", "Research", "No group"), sections.map { it.title })
        assertEquals(listOf(listOf("boss"), listOf("cy"), listOf("ada", "dee")), sections.map { s -> s.agents.map { it.id } })
    }

    @Test
    fun without_groups_the_rest_is_just_the_agents() {
        val view = AgentsView(agents = listOf(agent("ada"), agent("cy")), archived = emptyList(), groups = emptyList(), chiefId = null)
        assertEquals(listOf("Agents"), agentSections(view).map { it.title })
    }

    @Test
    fun a_place_names_the_home_device() {
        assertEquals("On Studio", agentPlaceLabel(agent("a")))
        assertEquals("Sandbox on Studio", agentPlaceLabel(agent("a", place = AgentPlace.SANDBOX)))
        assertEquals("Cloud, from Studio", agentPlaceLabel(agent("a", place = AgentPlace.CLOUD)))
        assertEquals("On Unknown device", agentPlaceLabel(agent("a", home = null)))
    }

    @Test
    fun an_agent_request_says_what_it_would_change() {
        assertEquals("Add agent “Scout”", needsTitle(needs(NeedsYouKind.AGENT_REQUEST, chat = null, request = request(AgentChangeKind.CREATE))))
        assertEquals("Archive agent “Scout”", needsTitle(needs(NeedsYouKind.AGENT_REQUEST, chat = null, request = request(AgentChangeKind.ARCHIVE))))
        assertEquals("Scout", needsTitle(needs(NeedsYouKind.ASKS)))
    }

    @Test
    fun an_mcp_request_names_the_server_and_its_computer() {
        fun mcp(change: McpChangeKind, lines: List<RequestLine> = emptyList(), server: String? = "github") = needs(
            NeedsYouKind.MCP_REQUEST, chat = null, agentName = "Ada",
            request = RequestView(
                id = "r1", deviceId = "mac", deviceName = "Studio", change = null, targetAgentId = null,
                app = null, appName = null, tool = null, lines = lines, mcpChange = change, serverId = server,
            ),
        )
        assertEquals("Add MCP server “GitHub”", needsTitle(mcp(McpChangeKind.ADD, listOf(RequestLine(field = "name", value = "GitHub", before = null)))))
        assertEquals("Remove MCP server “github”", needsTitle(mcp(McpChangeKind.REMOVE)))
        assertEquals("Turn on MCP server “github”", needsTitle(mcp(McpChangeKind.ENABLE)))
        assertEquals("Turn off an MCP server", needsTitle(mcp(McpChangeKind.DISABLE, server = null)))
        assertEquals("Ada · On Studio · Needs approval", needsDetail(mcp(McpChangeKind.ADD)))
        assertNull(needsDone(mcp(McpChangeKind.ADD)))
    }

    @Test
    fun a_needs_row_says_who_and_why() {
        val integration = needs(NeedsYouKind.INTEGRATION_REQUEST, chat = null, request = request(app = "linear", appName = "Linear"), agentName = "Ada")
        assertEquals("Ada · Linear · Needs approval", needsDetail(integration))
        assertEquals("Ada · Asks you · Main chat", needsDetail(needs(NeedsYouKind.ASKS, agentName = "Ada", main = true)))
        assertEquals("Finished", needsDetail(needs(NeedsYouKind.DONE)))
    }

    @Test
    fun only_notes_and_finished_chats_can_be_marked_done() {
        assertEquals(NeedsDone.DISMISS, needsDone(needs(NeedsYouKind.ASKS, note = "Pick a name")))
        assertEquals(NeedsDone.SEEN, needsDone(needs(NeedsYouKind.DONE)))
        assertEquals(NeedsDone.SEEN, needsDone(needs(NeedsYouKind.FAILED)))
        assertNull(needsDone(needs(NeedsYouKind.ASKS)))
        assertNull(needsDone(needs(NeedsYouKind.AGENT_REQUEST, chat = null, request = request(AgentChangeKind.CREATE))))
    }

    @Test
    fun open_tasks_are_counted_in_words() {
        assertNull(openTasksLabel(0u))
        assertEquals("1 open task", openTasksLabel(1u))
        assertEquals("4 open tasks", openTasksLabel(4u))
    }

    @Test
    fun an_answer_reads_as_its_outcome() {
        assertEquals("Approved", requestOutcomeLabel(RequestOutcome(status = RequestStatus.APPROVED, error = null)))
        assertEquals("Declined", requestOutcomeLabel(RequestOutcome(status = RequestStatus.DECLINED, error = null)))
        assertEquals(
            "Approved, but it couldn't be done: no such group",
            requestOutcomeLabel(RequestOutcome(status = RequestStatus.FAILED, error = "no such group")),
        )
        assertEquals("Still waiting. Try again.", requestOutcomeLabel(RequestOutcome(status = RequestStatus.PENDING, error = null)))
    }

    @Test
    fun a_changed_line_shows_what_it_was() {
        assertEquals("Scout", requestLineValue(RequestLine(field = "Name", value = "Scout", before = null)))
        assertEquals("Scout → Ranger", requestLineValue(RequestLine(field = "Name", value = "Ranger", before = "Scout")))
    }

    @Test
    fun devices_list_computers_with_their_sandboxes_first() {
        val tree = DeviceTree(
            computers = listOf(
                ComputerNode(device = device("mac"), sandboxes = listOf(device("box", DeviceKind.SANDBOX))),
                ComputerNode(device = device("server", DeviceKind.SERVER), sandboxes = emptyList()),
            ),
            cloud = listOf(device("cloud", DeviceKind.CLOUD)),
            phones = listOf(device("phone", DeviceKind.PHONE)),
            straySandboxes = listOf(device("stray", DeviceKind.SANDBOX)),
            allManual = false,
        )
        assertEquals(
            listOf("mac" to false, "box" to true, "server" to false, "cloud" to false, "phone" to false, "stray" to false),
            deviceRows(tree).map { (node, nested) -> node.id to nested },
        )
        assertEquals("Only by hand", placementLabel(DevicePlacement.MANUAL))
    }
}

class ReleaseNewsTest {
    @Test fun onlyReturningAccountsOnAnIdleLaunchGetNews() {
        for (mask in 0 until 32) {
            val show = shouldOfferNews(
                onboarded = mask and 1 != 0, seen = mask and 2 != 0, demo = mask and 4 != 0,
                routed = mask and 8 != 0, busy = mask and 16 != 0,
            )
            assertEquals(mask == 1, show)
        }
    }

    @Test fun explicitLaunchesNeverReceiveNews() {
        val plain = codes.wavex.android.core.LaunchOptions()
        assertEquals(false, plain.routesAroundNews())
        for (launch in listOf(
            plain.copy(route = "agents"), plain.copy(route = "welcome"), plain.copy(companion = "terminal"),
            plain.copy(sendOnOpen = "draft"), plain.copy(voiceStage = true), plain.copy(voicePreview = true),
            plain.copy(voiceSelfTest = true), plain.copy(signedOut = true), plain.copy(demo = true),
        )) assertEquals(true, launch.routesAroundNews())
        assertEquals(listOf("Open Agents", "Open Settings"), releaseNews.map { it.action })
    }

    @Test fun separateAccountsAndDestinations() {
        assertEquals("news.3.0:a", newsKey("a"))
        assertEquals("news.3.0:b", newsKey("b"))
        assertEquals(listOf(PhoneTab.Agents, PhoneTab.Settings), releaseNews.map { it.tab })
        assertEquals(listOf("Agents and team", "Voice and devices"), releaseNews.map { it.title })
        assertEquals("Board", BOARD_TITLE)
        assertEquals("Archive main chat and continue", CONTINUE_MENU)
        assertEquals("Archive and continue", CONTINUE_ACTION)
    }
}
