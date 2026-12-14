package codes.wavex.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.wavex_core.AgentMood
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentSandbox
import uniffi.wavex_core.AgentStatus
import uniffi.wavex_core.AgentTask
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.AgentsException
import uniffi.wavex_core.ChatConfig
import uniffi.wavex_core.ChatIndicator
import uniffi.wavex_core.RequestLine
import uniffi.wavex_core.RequestView
import uniffi.wavex_core.SandboxLevel
import uniffi.wavex_core.TaskLane

class AgentEditsTest {
    @Test
    fun cloudConsentAndDeletionAreSpecificToTheMachine() {
        val cloud = agent(apps = listOf("mail")).copy(place = AgentPlace.CLOUD)
        val draft = AgentForm.of(cloud).draft(false, listOf("mail"), null)
        assertNull(draft.allowedIntegrations)
        assertEquals("mac", draft.homeDeviceId)
        assertTrue(deleteBody(cloud).contains("permanently"))
        assertTrue(archiveBody(cloud).contains("keeps"))
        assertTrue(DELETE_REQUEST_NOTE.contains("permanently"))
        assertTrue(!DELETE_REQUEST_NOTE.contains("folder stays"))
        assertTrue(!canApproveDeletion(null) && !canApproveDeletion(AgentPlace.UNKNOWN))
        assertTrue(cloudWarning(uniffi.wavex_core.CloudCommand.SET_UP)!!.contains("credits"))
        assertTrue(cloudWarning(uniffi.wavex_core.CloudCommand.START_FRESH)!!.contains("permanently"))
        assertNull(cloudWarning(uniffi.wavex_core.CloudCommand.RETRY))
        assertTrue(CLOUD_CREATE.contains("credits"))
        val offer = uniffi.wavex_core.CloudAgentOffer("mac", "1 credit per minute", listOf(
            uniffi.wavex_core.CloudAgentModel("codex", "nova", "Nova", emptyList()),
        ))
        val form = AgentForm.of(cloud).copy(model = "nova")
        assertTrue(form.canSaveCloud(offer))
        assertTrue(!form.copy(homeDeviceId = "other").canSaveCloud(offer))
        assertTrue(!form.copy(model = "local").canSaveCloud(offer))
        assertTrue(!form.canSaveCloud(null))
        assertTrue(!form.canSaveCloud(offer.copy(models = emptyList())))
    }

    private val had = ChatConfig("codex", "gpt-5", "high", mapOf("speed" to "fast"), SandboxLevel.WORKSPACE_WRITE, "auto")

    private fun agent(
        sandbox: AgentSandbox? = null,
        apps: List<String>? = null,
        servers: List<String>? = null,
        home: String? = "Studio",
    ) = AgentView(
        id = "a1", name = "Ada", emoji = "🦊", image = null, hue = "blue", role = "Research",
        groupId = "g1", groupName = "Lab", chief = false, homeDeviceId = "mac", homeDeviceName = home,
        runDeviceId = "mac", place = AgentPlace.HOST, mainChatId = null, archived = false, createdAtMs = 0,
        mood = AgentMood.IDLE, status = AgentStatus.IDLE, offline = false, asleepUntilMs = null,
        needsCount = 0u, workingCount = 0u, openTasks = 0u, tasks = emptyList(),
        instructions = "Be brief.", config = had, voice = "ash", chiefMarked = true,
        allowedIntegrations = apps, allowedServers = servers, sandbox = sandbox,
    )

    private fun task(id: String, rank: String? = null, activity: Long = 0, picked: TaskLane? = null) = AgentTask(
        chatId = id, title = id, lane = TaskLane.DOING, pickedLane = picked, rank = rank,
        assignedByChatId = null, assignedByAgentId = null, assignedByAgentName = null, needs = null, asks = false,
        indicator = ChatIndicator.IDLE, createdAtMs = 0, lastActivityMs = activity,
    )

    @Test
    fun a_form_starts_as_the_agent_is() {
        val form = AgentForm.of(agent(apps = listOf("linear"), servers = listOf("github")))
        assertEquals("Ada", form.name)
        assertEquals("Research", form.role)
        assertEquals("🦊", form.emoji)
        assertEquals("g1", form.groupId)
        assertEquals("Be brief.", form.instructions)
        assertEquals("codex", form.harness)
        assertEquals("gpt-5", form.model)
        assertEquals("high", form.reasoning)
        assertEquals("auto", form.access)
        assertEquals("ash", form.voice)
        assertTrue(form.chief)
        assertEquals(listOf("linear"), form.apps)
        assertEquals(false, form.allServers)
        assertEquals(listOf("github"), form.servers)
        assertTrue(AgentForm.of(agent()).allServers)
    }

    @Test
    fun a_draft_trims_and_keeps_one_emoji() {
        val draft = AgentForm(name = "  Ada ", role = "  ", emoji = " 🦊🐻 ", homeDeviceId = "mac").draft(making = true, appsListed = null, serversListed = null)
        assertEquals("Ada", draft.name)
        assertNull(draft.role)
        assertEquals("🦊", draft.emoji)
        assertEquals("mac", draft.homeDeviceId)
        assertNull(draft.config)
        assertNull(draft.allowedIntegrations)
        assertNull(draft.allowedServers)
        // Where an agent lives is set when it's made.
        assertNull(AgentForm(name = "Ada", homeDeviceId = "mac").draft(making = false, appsListed = null, serversListed = null).homeDeviceId)
    }

    @Test
    fun the_config_keeps_what_the_form_does_not_show() {
        val form = AgentForm.of(agent())
        assertEquals(had, form.config)
        // A model's own options go with that model.
        assertEquals(had.copy(model = "gpt-5-mini", reasoning = null, modelOptions = emptyMap()), form.copy(model = "gpt-5-mini", reasoning = null).config)
        assertEquals(
            ChatConfig("claude", null, null, emptyMap(), SandboxLevel.WORKSPACE_WRITE, null),
            form.copy(harness = "claude", model = null, reasoning = null, access = null).config,
        )
        assertNull(form.copy(harness = null).config)
    }

    @Test
    fun apps_it_may_use_keep_what_the_page_could_not_list() {
        val form = AgentForm.of(agent(apps = listOf("linear", "hidden"))).copy(apps = listOf("notion"))
        assertEquals(listOf("notion", "hidden"), form.draft(false, appsListed = listOf("linear", "notion"), serversListed = null).allowedIntegrations)
        assertEquals(listOf("linear", "hidden"), form.draft(false, appsListed = null, serversListed = null).allowedIntegrations)
        assertNull(AgentForm.of(agent(apps = listOf("linear"))).copy(apps = emptyList()).draft(false, listOf("linear"), null).allowedIntegrations)
    }

    @Test
    fun named_servers_keep_what_the_page_could_not_list() {
        val form = AgentForm.of(agent(servers = listOf("z"))).copy(servers = listOf("b"))
        assertEquals(listOf("b", "z"), form.draft(false, null, serversListed = listOf("a", "b")).allowedServers)
        assertEquals(listOf("z"), form.draft(false, null, serversListed = null).allowedServers)
        assertNull(form.copy(allServers = true).draft(false, null, listOf("a")).allowedServers)
        assertEquals(listOf("a"), AgentForm(name = "Ada", allServers = false, servers = listOf("a")).draft(true, null, null).allowedServers)
    }

    @Test
    fun an_emoji_field_holds_the_one_typed_last() {
        assertEquals("b", lastGrapheme("ab"))
        assertEquals("🐻", lastGrapheme(" 🦊🐻 "))
        assertEquals("", lastGrapheme("   "))
        assertEquals("🦊", firstGrapheme("🦊🐻"))
    }

    @Test
    fun instructions_are_counted_as_the_engine_counts_them() {
        assertEquals(4, instructionUnits("a\"b"))
        assertEquals(2, instructionUnits("\n"))
        assertEquals(6, instructionUnits("\u0001"))
        assertEquals(2, instructionUnits("😀"))
        assertEquals(1, instructionUnits("é"))
        assertEquals("2 / 12,000", instructionsCounter("ab"))
        assertEquals("12,001 / 12,000", instructionsCounter("x".repeat(12_001)))
    }

    @Test
    fun ranks_sort_between_their_neighbours() {
        assertEquals("n", rankBetween(null, null))
        assertEquals("q", rankBetween("n", "t"))
        assertEquals("an", rankBetween("a", "b"))
        assertEquals(listOf("n", "t", "w"), ranksAfter(null, 3))
        val r = rankBetween("a", "b")
        assertTrue("a" < r && r < "b")
    }

    @Test
    fun the_detail_board_filters_then_sorts_each_lane() {
        val tasks = listOf(
            task("moved", rank = "t"), task("other", rank = "a").copy(lane = TaskLane.DONE),
            task("older", activity = 1), task("first", rank = "n"), task("latest", activity = 9),
        )
        assertEquals(listOf("first", "moved", "latest", "older"), boardLane(tasks, TaskLane.DOING).map { it.chatId })
        assertEquals(listOf("other"), boardLane(tasks, TaskLane.DONE).map { it.chatId })
    }

    @Test
    fun a_lane_reads_placed_tasks_first_then_the_latest() {
        val order = boardOrder(listOf(task("old", activity = 1), task("placed", rank = "n"), task("new", activity = 9)))
        assertEquals(listOf("placed", "new", "old"), order.map { it.chatId })
    }

    @Test
    fun moving_a_task_puts_it_at_the_end_and_fixes_the_ones_before() {
        val lane = listOf(task("t1", rank = "n"), task("t2", activity = 5, picked = TaskLane.DOING), task("t3", activity = 9))
        assertEquals(
            listOf(LaneWrite("t3", null, "t"), LaneWrite("t2", TaskLane.DOING, "w"), LaneWrite("x", TaskLane.DOING, "y")),
            moveToEnd("x", TaskLane.DOING, lane),
        )
        // A task already in the lane goes to its end as well.
        assertEquals(listOf(LaneWrite("t1", TaskLane.DONE, "t")), moveToEnd("t1", TaskLane.DONE, listOf(task("t1", rank = "n"), task("t0", rank = "n"))).takeLast(1))
    }

    @Test
    fun archiving_and_deleting_say_what_happens_to_a_sandbox() {
        assertEquals("Archive Ada?", archiveTitle(agent()))
        assertEquals("Its chats and its folder stay, and you can bring it back from the agents page.", archiveBody(agent()))
        assertEquals(
            "Box stops its sandbox and keeps the sandbox's disk. After you bring the agent back, start the sandbox again from its page.",
            archiveBody(agent(sandbox = AgentSandbox(keeperDeviceId = "mac", keeperDeviceName = "box"))),
        )
        assertEquals("Delete Ada?", deleteTitle(agent()))
        assertEquals("Its chats stay as ordinary chats, and its folder stays on its computer.", deleteBody(agent()))
        assertEquals(
            "Studio deletes its sandbox and the sandbox's disk. Its chats stay as ordinary chats, and its folder stays on Studio.",
            deleteBody(agent(sandbox = AgentSandbox(keeperDeviceId = "mac"))),
        )
        assertEquals(
            "Its computer deletes its sandbox and the sandbox's disk. Its chats stay as ordinary chats, and its folder stays on its computer.",
            deleteBody(agent(sandbox = AgentSandbox(keeperDeviceId = "mac"), home = null)),
        )
    }

    @Test
    fun groups_are_counted_in_words() {
        assertEquals("No agents", groupMembers(0))
        assertEquals("1 agent", groupMembers(1))
        assertEquals("3 agents", groupMembers(3))
        assertEquals("Delete Lab? It has no agents.", deleteGroupBody("Lab", 0))
        assertEquals("Delete Lab? Its agent stays, in no group.", deleteGroupBody("Lab", 1))
        assertEquals("Delete Lab? Its 2 agents stay, in no group.", deleteGroupBody("Lab", 2))
        assertEquals(17, AGENT_HUE_NAMES.size)
        assertEquals("Fuchsia", titled("fuchsia"))
    }

    @Test
    fun a_problem_reads_as_a_sentence() {
        assertEquals("Studio is offline.", agentsProblem(AgentsException.Offline("mac", "Studio is offline")))
        assertEquals("No more than one chief!", agentsProblem(AgentsException.Refused("No more than one chief!")))
        assertEquals("Something went wrong: boom.", agentsProblem(AgentsException.Internal("boom")))
        assertEquals("It's no longer there: it may have been deleted on another device.", agentsProblem(AgentsException.NotFound("agent")))
        assertEquals("Couldn't reach Wavex. Check your connection and try again.", agentsProblem(AgentsException.Network("down")))
        assertEquals("", sentence("  "))
    }

    @Test
    fun the_editor_names_places_and_access() {
        assertEquals("In its folder on Studio, with what that computer has.", placeNote(AgentPlace.HOST, "Studio"))
        assertEquals("In a machine of its own on the computer Wavex picks, with its folder shared in.", placeNote(AgentPlace.SANDBOX, PICKED_COMPUTER))
        assertNull(placeNote(AgentPlace.CLOUD, "Studio"))
        assertEquals("In its own sandbox", placeLabel(AgentPlace.SANDBOX))
        assertEquals(DEVICE_DEFAULT, accessLabel(null))
        assertEquals("Full access", accessLabel("full-access"))
        assertEquals("custom", accessLabel("custom"))
    }

    @Test
    fun an_mcp_request_names_its_server_as_it_was_added() {
        fun request(lines: List<RequestLine>, server: String?) = RequestView(
            id = "r1", deviceId = "mac", deviceName = "Studio", change = null, targetAgentId = null,
            app = null, appName = null, tool = null, lines = lines, serverId = server,
        )
        assertEquals("github", mcpServer(request(listOf(RequestLine(field = "preset", value = "github", before = null)), "srv1")))
        assertEquals("GitHub", mcpServer(request(listOf(RequestLine(field = "preset", value = "github", before = null), RequestLine(field = "name", value = "GitHub", before = null)), null)))
        assertEquals("srv1", mcpServer(request(listOf(RequestLine(field = "name", value = "", before = null)), "srv1")))
        assertNull(mcpServer(request(emptyList(), null)))
    }

    @Test
    fun a_home_devices_no_to_a_new_main_chat_is_shown_word_for_word() {
        val busy = "Ledger is still working in its main chat. Wait until it is done or stop it, then archive the chat and start a new one"
        assertEquals(busy, continueProblem(AgentsException.Refused(busy)))
        assertEquals(
            "Studio needs a newer Wavex to start a new main chat: update Wavex there.",
            continueProblem(AgentsException.Unsupported("mac", null, "Studio needs a newer Wavex to start a new main chat: update Wavex there")),
        )
    }
}
