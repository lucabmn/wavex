package codes.wavex.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import codes.wavex.android.core.CloudStore
import uniffi.wavex_core.AgentStatus
import uniffi.wavex_core.ChatIndicator
import uniffi.wavex_core.CoreException
import uniffi.wavex_core.TeamAccess
import uniffi.wavex_core.TeamAgentView
import uniffi.wavex_core.TeamChatReadOnly
import uniffi.wavex_core.TeamChatView
import uniffi.wavex_core.TeamException
import uniffi.wavex_core.TeamReach
import uniffi.wavex_core.TeamRefusal
import uniffi.wavex_core.TeamRight
import uniffi.wavex_core.TeamView

class TeamTest {
    @Test
    fun revokedChatsHideTheirLoadedTranscriptWhileReadOnlyChatsStayVisible() {
        assertTrue(teamTranscriptVisible(null, null, null))
        assertTrue(teamTranscriptVisible("org", "org", null))
        assertTrue(teamTranscriptVisible("org", "org", TeamChatReadOnly.STARTED_BY_AGENT))
        assertTrue(teamTranscriptVisible("org", "org", TeamChatReadOnly.AGENT_ARCHIVED))
        assertFalse(teamTranscriptVisible("org", "org", TeamChatReadOnly.NO_RIGHT))
        assertFalse(teamTranscriptVisible("org", null, null))
        assertFalse(teamTranscriptVisible("org", "other", null))
    }

    private fun chat(
        id: String,
        thread: String = id,
        archived: Boolean = false,
        title: String = id,
        preview: String? = null,
        why: TeamChatReadOnly? = if (thread == id) null else TeamChatReadOnly.STARTED_BY_AGENT,
    ) = TeamChatView(
        id = id, threadId = thread, parentChatId = if (thread == id) null else thread, readOnly = why != null,
        title = title, hasTitle = title.isNotEmpty(), preview = preview, archived = archived, unseen = false,
        indicator = ChatIndicator.IDLE, lastActivityMs = 0, createdAtMs = 0, timeLabel = "", memberName = null,
        readOnlyReason = why,
    )

    private fun agent(
        id: String,
        canChat: Boolean = true,
        chats: List<TeamChatView> = emptyList(),
        integrations: List<String> = emptyList(),
        right: TeamRight = if (canChat) TeamRight.USE else TeamRight.SEE,
        reach: TeamReach? = null,
        archived: Boolean = false,
        homeMissing: Boolean = false,
        consented: Boolean = false,
        consentedApps: List<String> = emptyList(),
        unconsentedApps: List<String> = emptyList(),
    ) = TeamAgentView(
        id = id, name = id.replaceFirstChar { it.uppercase() }, emoji = null, image = null, hue = "teal", role = null,
        groupName = null, status = if (reach == TeamReach.UNREACHABLE) AgentStatus.OFFLINE else AgentStatus.IDLE, right = right,
        canChat = canChat, consented = consented, consentedAtMs = if (consented) 1L else null, integrations = integrations,
        integrationsKnown = true, canCall = false, chats = chats, reach = reach, archived = archived,
        homeMissing = homeMissing, consentedApps = consentedApps, unconsentedApps = unconsentedApps,
    )

    private fun team(
        org: String,
        name: String? = "Harbor Studio",
        agents: List<TeamAgentView> = emptyList(),
        access: TeamAccess = TeamAccess.Member,
        synced: Boolean = true,
    ) = TeamView(orgId = org, name = name, revision = 1u, memberId = "m1", access = access, synced = synced, agents = agents)

    @Test
    fun a_team_with_agents_has_a_section_under_its_name() {
        val sections = teamSections(listOf(team("o1", agents = listOf(agent("marlow"), agent("pike", canChat = false)))))
        assertEquals(listOf("Harbor Studio"), sections.map { it.title })
        assertEquals(listOf("marlow", "pike"), sections[0].agents.map { it.id })
        assertNull(sections[0].closedOut)
        assertFalse(sections[0].stale)
    }

    @Test
    fun a_team_that_shares_no_agent_has_no_section() {
        assertTrue(teamSections(listOf(team("o1"))).isEmpty())
    }

    @Test
    fun a_team_not_heard_from_yet_says_its_state_is_the_saved_one() {
        assertTrue(teamSections(listOf(team("o1", agents = listOf(agent("marlow")), synced = false)))[0].stale)
    }

    @Test
    fun a_team_that_closed_the_member_out_says_why_instead_of_its_agents() {
        val closed = team("o1", agents = listOf(agent("marlow")), access = TeamAccess.ClosedOut("You were removed from Harbor Studio."))
        val section = teamSections(listOf(closed)).single()
        assertEquals("You were removed from Harbor Studio.", section.closedOut)
        assertTrue(section.agents.isEmpty())
    }

    @Test
    fun a_team_without_a_name_is_still_headed() {
        assertEquals("Team", teamName(team("o1", name = null)))
        assertEquals("Team", teamName(team("o1", name = " ")))
    }

    @Test
    fun a_team_chat_is_found_with_its_team_and_agent() {
        val teams = listOf(team("o1", agents = listOf(agent("pike", canChat = false), agent("marlow", chats = listOf(chat("notes"), chat("changes", thread = "notes"))))))
        val found = teamChatOf(teams, "changes")
        assertEquals("o1", found?.orgId)
        assertEquals("marlow", found?.agent?.id)
        assertEquals(true, found?.chat?.readOnly)
        assertEquals("Harbor Studio", found?.teamName)
        assertNull(teamChatOf(teams, "chat-veil"))
    }

    @Test
    fun a_thread_is_put_away_as_one() {
        val marlow = agent(
            "marlow",
            chats = listOf(
                chat("notes"), chat("changes", thread = "notes"), chat("stale", thread = "notes", archived = true),
                chat("old", archived = true), chat("old-child", thread = "old"),
            ),
        )
        val chats = teamChats(marlow)
        assertEquals(listOf("notes", "changes"), chats.open.map { it.id })
        // A started chat put away by itself, while its thread is in use, is archived after the threads.
        assertEquals(listOf("old", "old-child", "stale"), chats.archived.map { it.id })
    }

    @Test
    fun a_started_chat_put_away_by_itself_says_which_chat_it_came_from() {
        val marlow = agent(
            "marlow",
            chats = listOf(chat("notes", title = "Release notes"), chat("stale", thread = "notes", archived = true), chat("old", archived = true), chat("old-child", thread = "old")),
        )
        val archived = teamChats(marlow).archived
        val stale = archived.single { it.id == "stale" }
        assertTrue(teamChatIsLoose(stale, archived))
        assertFalse("one under its thread sits there", teamChatIsLoose(archived.single { it.id == "old-child" }, archived))
        assertFalse("the member's own chat is no started one", teamChatIsLoose(archived.single { it.id == "old" }, archived))
        assertEquals("Started by Marlow in “Release notes” · Read only", teamLooseChatDetail(stale, marlow))
        assertTrue("only read: it was started by the agent", stale.readOnly)
        // Where the chat it came from isn't known, it says what any started chat says.
        assertEquals("Started by Marlow · Read only", teamLooseChatDetail(chat("lost", thread = "gone", archived = true), marlow))
    }

    @Test
    fun a_chat_is_nobodys_until_it_is_known_and_then_stays_whose_it_was() {
        // Opened before the teams and the own chats were read: neither.
        assertEquals(ChatOwner.Unknown, settleOwner(ChatOwner.Unknown, own = false, teamOrg = null))
        // Then whichever shows it first, the person's own before a team's, as the core does.
        assertEquals(ChatOwner.Team("o1"), settleOwner(ChatOwner.Unknown, own = false, teamOrg = "o1"))
        assertEquals(ChatOwner.Own, settleOwner(ChatOwner.Unknown, own = true, teamOrg = null))
        assertEquals(ChatOwner.Own, settleOwner(ChatOwner.Unknown, own = true, teamOrg = "o1"))
        // Once settled it stays, also for a chat the team stops showing.
        assertEquals(ChatOwner.Team("o1"), settleOwner(ChatOwner.Team("o1"), own = false, teamOrg = null))
        assertEquals(ChatOwner.Own, settleOwner(ChatOwner.Own, own = false, teamOrg = "o1"))
    }

    @Test
    fun the_cores_errors_say_a_read_only_chat_as_the_team_pages_do() {
        for (why in TeamChatReadOnly.entries) {
            assertEquals(teamReadOnlyRefusal(why), CloudStore.message(CoreException.ReadOnly(why, "core words")))
        }
        // The core's sentence, never the bindings' "reason=…".
        assertEquals("down", CloudStore.message(CoreException.Network("down")))
    }

    @Test
    fun a_started_chat_says_who_started_it() {
        val marlow = agent("marlow")
        assertEquals("Started by Marlow · Read only", teamChatDetail(chat("changes", thread = "notes", preview = "Merged"), marlow))
        assertEquals("Merged", teamChatDetail(chat("notes", preview = "Merged"), marlow))
        assertNull(teamChatDetail(chat("notes"), marlow))
        assertEquals("New chat", teamChatTitle(chat("notes", title = "")))
        assertTrue(teamChatIsStarted(chat("changes", thread = "notes")))
        assertFalse(teamChatIsStarted(chat("notes")))
    }

    @Test
    fun a_chat_of_an_archived_or_homeless_agent_is_read_only_and_not_said_to_be_started() {
        val finch = agent("finch", canChat = false, right = TeamRight.MANAGE, archived = true)
        val handbook = chat("handbook", preview = "Updated the page", why = TeamChatReadOnly.AGENT_ARCHIVED)
        assertEquals("Read only · Updated the page", teamChatDetail(handbook, finch))
        assertEquals("Read only", teamChatDetail(chat("handbook", why = TeamChatReadOnly.AGENT_HOMELESS), finch))
        assertFalse("the member's own chat sits at the top of its thread", teamChatIsStarted(handbook))
    }

    @Test
    fun a_chat_whose_agent_the_member_may_not_use_is_not_opened_and_says_why() {
        val pike = agent("pike", canChat = false, right = TeamRight.SEE)
        val old = chat("old", preview = "Last words", why = TeamChatReadOnly.NO_RIGHT)
        assertTrue(teamChatIsClosed(old))
        assertFalse(teamChatIsClosed(chat("notes")))
        assertFalse(teamChatIsClosed(chat("handbook", why = TeamChatReadOnly.AGENT_ARCHIVED)))
        assertEquals("Can't be opened", teamChatDetail(old, pike))
        assertEquals(
            "You aren't allowed to use Pike, so this chat can't be opened. You can archive or delete it.",
            teamReadOnly(TeamChatReadOnly.NO_RIGHT, "Pike"),
        )
    }

    @Test
    fun a_read_only_chat_says_why_in_place_of_the_composer() {
        assertEquals(
            "Marlow started this chat. You can read it, but not write in it.",
            teamReadOnly(TeamChatReadOnly.STARTED_BY_AGENT, "Marlow"),
        )
        assertEquals("Finch was archived. You can read this chat, but not write in it.", teamReadOnly(TeamChatReadOnly.AGENT_ARCHIVED, "Finch"))
        assertEquals(
            "Sable's device isn't available. You can read this chat, but not write in it.",
            teamReadOnly(TeamChatReadOnly.AGENT_HOMELESS, "Sable"),
        )
        assertEquals(teamReadOnly(TeamChatReadOnly.STARTED_BY_AGENT, "Marlow"), teamReadOnly(null, "Marlow"))
    }

    @Test
    fun writing_into_a_read_only_chat_is_refused_with_its_reason() {
        for (why in TeamChatReadOnly.entries) {
            val refused = CoreException.ReadOnly(why, "core words")
            assertEquals(teamReadOnlyRefusal(why), teamReadOnlyError(refused))
            val problem = teamProblem(refused)
            assertEquals("You can only read this chat", problem.title)
            assertEquals(teamReadOnlyRefusal(why), problem.detail)
        }
        assertEquals("This agent was archived. Its chats can be read, not written in.", teamReadOnlyRefusal(TeamChatReadOnly.AGENT_ARCHIVED))
        assertEquals(
            "This agent's device isn't available. Its chats can be read, not written in.",
            teamReadOnlyRefusal(TeamChatReadOnly.AGENT_HOMELESS),
        )
        assertNull(teamReadOnlyError(CoreException.Network("down")))
        assertNull(teamReadOnlyError(IllegalStateException("x")))
    }

    @Test
    fun the_apps_are_told_to_everyone_the_agent_is_shown_to() {
        assertEquals("None", teamAppList(emptyList()))
        assertEquals("Linear, GitHub", teamAppList(listOf("Linear", "GitHub")))
        assertEquals("None", teamAppList(agent("pike", canChat = false).integrations))
    }

    @Test
    fun the_switch_names_what_the_yes_is_for_and_before_it_what_it_would_be_for() {
        val apps = listOf("github", "linear", "notion")
        val agreed = agent(
            "marlow", integrations = apps, consented = true,
            consentedApps = listOf("github", "linear"), unconsentedApps = listOf("notion"),
        )
        assertEquals(listOf("github", "linear"), teamConsentApps(agreed))
        val asked = agent("marlow", integrations = apps, unconsentedApps = apps)
        assertEquals(apps, teamConsentApps(asked))
    }

    @Test
    fun only_a_member_who_may_use_an_agent_still_in_use_is_asked_for_a_yes() {
        assertTrue(teamMayConsent(agent("marlow")))
        assertTrue(teamMayConsent(agent("sable", reach = TeamReach.UNREACHABLE)))
        assertTrue(teamMayConsent(agent("nest", canChat = false, right = TeamRight.USE, homeMissing = true)))
        assertFalse(teamMayConsent(agent("pike", canChat = false)))
        assertFalse(teamMayConsent(agent("finch", canChat = false, right = TeamRight.MANAGE, archived = true)))
    }

    @Test
    fun an_agent_that_can_only_be_seen_says_so() {
        assertEquals("Idle", teamStatusLabel(agent("marlow")))
        assertEquals("Idle · View only", teamStatusLabel(agent("pike", canChat = false)))
    }

    @Test
    fun an_agent_whose_machine_is_away_is_not_reachable_and_one_not_known_claims_nothing() {
        assertEquals("Not reachable", teamStatusLabel(agent("sable", reach = TeamReach.UNREACHABLE)))
        assertEquals("Idle", teamStatusLabel(agent("marlow", reach = TeamReach.REACHABLE)))
        assertEquals("Idle", teamStatusLabel(agent("marlow", reach = null)))
    }

    @Test
    fun an_archived_or_homeless_agent_says_why_no_chat_is_started() {
        val finch = agent("finch", canChat = false, right = TeamRight.MANAGE, archived = true)
        assertEquals("Idle · Archived", teamStatusLabel(finch))
        assertEquals(TEAM_ARCHIVED_NOTE, teamNoChat(finch))
        val nest = agent("nest", canChat = false, right = TeamRight.USE, homeMissing = true)
        assertEquals("Idle · Device not available", teamStatusLabel(nest))
        assertEquals(TEAM_HOMELESS_NOTE, teamNoChat(nest))
        assertTrue(TEAM_HOMELESS_NOTE.startsWith("This agent's device isn't available"))
        assertEquals(TEAM_NO_CHAT_RIGHT, teamNoChat(agent("pike", canChat = false)))
    }

    @Test
    fun a_refusal_is_named_and_keeps_the_teams_sentence() {
        val refused = teamProblem(TeamException.Refused(TeamRefusal.NOT_GRANTED, "A team admin has to let you use Pike."))
        assertEquals("You may see this agent, but not use it", refused.title)
        assertEquals("A team admin has to let you use Pike.", refused.detail)
        val rejected = teamProblem(TeamException.Rejected(null, ""))
        assertEquals("The team didn't allow this", rejected.title)
        assertNull(rejected.detail)
        assertEquals("This chat was started by the agent", teamProblem(TeamException.Rejected(TeamRefusal.STARTED_CHAT, "no")).title)
    }

    @Test
    fun the_newer_refusals_have_names_of_their_own() {
        assertEquals("This agent was archived", teamRefusalLabel(TeamRefusal.AGENT_ARCHIVED))
        assertEquals("This agent's device isn't available", teamRefusalLabel(TeamRefusal.AGENT_HOMELESS))
        assertEquals("Couldn't start the chat", teamRefusalLabel(TeamRefusal.CHAT_ID_TAKEN))
        assertEquals("Your space for files in this team is full", teamRefusalLabel(TeamRefusal.MEMBER_QUOTA))
        // The team's words there are a code and a rule of its own: the member is told what helps instead.
        val quota = teamProblem(TeamException.Rejected(TeamRefusal.MEMBER_QUOTA, "member_quota_exceeded"))
        assertEquals("Your space for files in this team is full", quota.title)
        // The space frees as the agent's device collects the files: the engine deletes what it fetched (edge/src/attachment-blobs.ts).
        assertEquals(
            "Your files wait until the agent's device collects them, which frees the space. Try again once it has, or send your message without files.",
            quota.detail,
        )
        val taken = teamProblem(TeamException.Rejected(TeamRefusal.CHAT_ID_TAKEN, "a chat's id is its first member's for good"))
        assertEquals("Try again. A new attempt starts a different chat.", taken.detail)
        // Every refusal reads as something.
        for (what in TeamRefusal.entries) assertTrue(what.name, teamRefusalLabel(what).isNotBlank())
    }

    @Test
    fun no_answer_says_nothing_was_sent() {
        val problem = teamProblem(TeamException.Unanswered())
        assertEquals("No answer from the team", problem.title)
        assertEquals("Nothing was sent. Try again when you're connected.", problem.detail)
    }

    @Test
    fun anything_else_is_still_said() {
        assertEquals("Couldn't do that", teamProblem(IllegalStateException("x")).title)
    }
}
