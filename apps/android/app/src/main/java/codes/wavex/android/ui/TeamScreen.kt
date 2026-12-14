package codes.wavex.android.ui

import android.util.Log
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.core.readOnlyRefusal
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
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

// A team is beside the person's own account and never part of it, so its
// words and its rows are kept here.

internal const val TEAM_UNSYNCED = "Showing the last saved state"
internal const val TEAM_NO_CHAT_RIGHT = "A team admin has to give you the right to use this agent before you can chat with it."
internal const val TEAM_GONE_CHAT = "This chat is no longer shared with you."

internal fun teamName(team: TeamView): String = team.name?.takeIf { it.isNotBlank() } ?: "Team"

internal fun teamClosedOut(team: TeamView): String? =
    (team.access as? TeamAccess.ClosedOut)?.reason?.ifBlank { "You're no longer in this team." }

/** One team's section on the Agents page. */
class TeamSection(val orgId: String, val title: String, val closedOut: String?, val stale: Boolean, val agents: List<TeamAgentView>)

/**
 * The teams as sections: one that closed the member out says why, one that
 * shares no agent has no section.
 */
internal fun teamSections(teams: List<TeamView>): List<TeamSection> = teams.mapNotNull { team ->
    val closed = teamClosedOut(team)
    when {
        closed != null -> TeamSection(team.orgId, teamName(team), closed, false, emptyList())
        team.agents.isEmpty() -> null
        else -> TeamSection(team.orgId, teamName(team), null, !team.synced, team.agents)
    }
}

/** One chat of a team's, with the team and the agent it is with. */
class TeamChatRef(val orgId: String, val teamName: String, val agent: TeamAgentView, val chat: TeamChatView)

/** The team's chat of this id, if the chat is a team's and still shown. */
internal fun teamChatOf(teams: List<TeamView>, chatId: String): TeamChatRef? {
    for (team in teams) {
        for (agent in team.agents) {
            val chat = agent.chats.firstOrNull { it.id == chatId } ?: continue
            return TeamChatRef(team.orgId, teamName(team), agent, chat)
        }
    }
    return null
}

/**
 * Whose a chat is. One opened before either is known (a cold start from a
 * notification or a link) is neither until it is, and is given nothing that
 * is only right for the person's own: no read mark, attachment, model,
 * files or call.
 */
internal sealed interface ChatOwner {
    data object Unknown : ChatOwner
    data object Own : ChatOwner
    data class Team(val orgId: String) : ChatOwner
}

/**
 * Settles whose a chat is once that is known, as the core does: the
 * person's own where their chats have it (`own`), else the team's whose
 * view shows it. Once settled it stays, also for a chat the team stops
 * showing.
 */
internal fun settleOwner(settled: ChatOwner, own: Boolean, teamOrg: String?): ChatOwner = when {
    settled != ChatOwner.Unknown -> settled
    own -> ChatOwner.Own
    teamOrg != null -> ChatOwner.Team(teamOrg)
    else -> ChatOwner.Unknown
}

/** An already loaded transcript must disappear too when the member loses read access. */
internal fun teamTranscriptVisible(org: String?, current: String?, reason: TeamChatReadOnly?): Boolean =
    org == null || (org == current && reason != TeamChatReadOnly.NO_RIGHT)

/** The member's chats with one agent: those in use, and those put away. */
class TeamChats(val open: List<TeamChatView>, val archived: List<TeamChatView>)

/**
 * A thread is the member's own chat and, under it, the chats the agent
 * started from it; it is put away as one. A started chat put away by itself
 * is left out of a thread still in use and is archived on its own, after
 * the threads, saying which chat it came from.
 */
internal fun teamChats(agent: TeamAgentView): TeamChats {
    val away = agent.chats.filter { it.id == it.threadId && it.archived }.map { it.threadId }.toSet()
    return TeamChats(
        open = agent.chats.filter { it.threadId !in away && !it.archived },
        archived = agent.chats.filter { it.threadId in away } + agent.chats.filter { it.threadId !in away && it.archived },
    )
}

internal fun teamChatTitle(chat: TeamChatView): String = chat.title.ifBlank { "New chat" }

/** A chat the agent started sits under the member's chat it came from. */
internal fun teamChatIsStarted(chat: TeamChatView): Boolean = chat.id != chat.threadId

/** A chat the agent started that is listed without the chat it came from: one put away by itself. */
internal fun teamChatIsLoose(chat: TeamChatView, listed: List<TeamChatView>): Boolean =
    teamChatIsStarted(chat) && listed.none { it.id == chat.threadId }

/** Under a loose chat's title: who started it and in which chat, where that chat is known. */
internal fun teamLooseChatDetail(chat: TeamChatView, agent: TeamAgentView): String? =
    agent.chats.firstOrNull { it.id == chat.threadId }
        ?.let { "Started by ${agent.name} in “${teamChatTitle(it)}” · Read only" }
        ?: teamChatDetail(chat, agent)

/** Under a chat's title: who started it, or that it is only read now, or else its last words. */
internal fun teamChatDetail(chat: TeamChatView, agent: TeamAgentView): String? {
    val preview = chat.preview?.takeIf { it.isNotBlank() }
    if (!chat.readOnly) return preview
    return when (chat.readOnlyReason) {
        TeamChatReadOnly.STARTED_BY_AGENT, null -> "Started by ${agent.name} · Read only"
        TeamChatReadOnly.AGENT_ARCHIVED, TeamChatReadOnly.AGENT_HOMELESS -> listOfNotNull("Read only", preview).joinToString(" · ")
        TeamChatReadOnly.NO_RIGHT -> "Can't be opened"
    }
}

/** Whether the chat can't be opened at all: its agent is one the member may not use, and the team gives none of it to read. */
internal fun teamChatIsClosed(chat: TeamChatView): Boolean = chat.readOnlyReason == TeamChatReadOnly.NO_RIGHT

/** Said of a chat whose agent the member may not use, in place of it. */
internal fun teamNoRight(agent: String): String =
    "You aren't allowed to use $agent, so this chat can't be opened. You can archive or delete it."

/** In place of the composer, in a chat that is only read. */
internal fun teamReadOnly(why: TeamChatReadOnly?, agent: String): String = when (why) {
    TeamChatReadOnly.STARTED_BY_AGENT, null -> "$agent started this chat. You can read it, but not write in it."
    TeamChatReadOnly.AGENT_ARCHIVED -> "$agent was archived. You can read this chat, but not write in it."
    TeamChatReadOnly.AGENT_HOMELESS -> "$agent's device isn't available. You can read this chat, but not write in it."
    TeamChatReadOnly.NO_RIGHT -> teamNoRight(agent)
}

/** What the core said when something was written into a chat that is only read; the words are `core`'s. */
internal fun teamReadOnlyRefusal(why: TeamChatReadOnly): String = readOnlyRefusal(why)

/** The words for `CoreException.ReadOnly` (its sentence is `reason`), or null for any other error. */
internal fun teamReadOnlyError(e: Throwable): String? = (e as? CoreException.ReadOnly)?.let { teamReadOnlyRefusal(it.why) }

internal fun teamConsentNote(agent: TeamAgentView): String =
    "${agent.name} only reads from your connected accounts and never changes anything there, and only in your own chats with it."

internal const val TEAM_ARCHIVED_NOTE = "This agent was archived. You can still read your chats with it."
internal const val TEAM_HOMELESS_NOTE = "This agent's device isn't available. You can still read your chats with it."
internal const val TEAM_NEW_SINCE = "New since you agreed"

/** Why no chat can be started with the agent: put away, without a device, or not given to use. */
internal fun teamNoChat(agent: TeamAgentView): String = when {
    agent.archived -> TEAM_ARCHIVED_NOTE
    agent.homeMissing -> TEAM_HOMELESS_NOTE
    else -> TEAM_NO_CHAT_RIGHT
}

/** Whether the member may say yes to the agent reading their connected accounts: given to use, and not put away. */
internal fun teamMayConsent(agent: TeamAgentView): Boolean = agent.right != TeamRight.SEE && !agent.archived

/**
 * The apps the consent switch names: on, the ones the yes is for; off, the
 * ones a first yes would be for, and is then sent for.
 */
internal fun teamConsentApps(agent: TeamAgentView): List<String> = if (agent.consented) agent.consentedApps else agent.integrations

/** The apps the agent may read, told to everyone it is shown to. */
internal fun teamAppList(apps: List<String>): String = if (apps.isEmpty()) "None" else apps.joinToString(", ")

/** How it is doing. Not reachable only where the team says its machine is away; while that isn't known, nothing is claimed. */
internal fun teamStatusText(agent: TeamAgentView): String =
    if (agent.reach == TeamReach.UNREACHABLE) "Not reachable" else agentStatusLabel(agent.status)

/** What keeps the member from chatting with it, where something does. */
internal fun teamStanding(agent: TeamAgentView): String? = when {
    agent.archived -> "Archived"
    agent.homeMissing -> "Device not available"
    !agent.canChat -> "View only"
    else -> null
}

internal fun teamStatusLabel(agent: TeamAgentView): String =
    teamStatusText(agent) + (teamStanding(agent)?.let { " · $it" } ?: "")

/** Why something asked of a team wasn't done: a name for it, and the team's own sentence where it gave one. */
class TeamProblem(val title: String, val detail: String?)

internal fun teamRefusalLabel(what: TeamRefusal?): String = when (what) {
    null -> "The team didn't allow this"
    TeamRefusal.NOT_GRANTED -> "You may see this agent, but not use it"
    TeamRefusal.STARTED_CHAT -> "This chat was started by the agent"
    TeamRefusal.NOT_OWN_CHAT -> "This chat belongs to another member"
    TeamRefusal.NO_CHAT -> "This chat is no longer there"
    TeamRefusal.DELETED_CHAT -> "This chat was deleted"
    TeamRefusal.CHAT_EXISTS -> "This chat already exists"
    TeamRefusal.NO_AGENT -> "This agent is no longer on the team"
    TeamRefusal.AGENT_ARCHIVED -> "This agent was archived"
    TeamRefusal.AGENT_HOMELESS -> "This agent's device isn't available"
    TeamRefusal.CHAT_ID_TAKEN -> "Couldn't start the chat"
    TeamRefusal.MEMBER_QUOTA -> "Your space for files in this team is full"
    TeamRefusal.NOT_A_MEMBERS_TO_WRITE, TeamRefusal.CHAT_FIELD, TeamRefusal.NOT_AGENTS_HOST,
    TeamRefusal.CHAT_ID, TeamRefusal.MOVED_CHAT, TeamRefusal.HOSTS_ONLY -> "Members can't change this"
}

/**
 * Under a refusal: the team's own sentence, except where what it gives is a
 * code or a rule of its own rather than words for the member.
 */
internal fun teamRefusalDetail(what: TeamRefusal?, said: String): String? = when (what) {
    TeamRefusal.CHAT_ID_TAKEN -> "Try again. A new attempt starts a different chat."
    TeamRefusal.MEMBER_QUOTA -> "Your files wait until the agent's device collects them, which frees the space. Try again once it has, or send your message without files."
    else -> said.takeIf { it.isNotBlank() }
}

/**
 * The one place that reads a team error's sentence. The bindings name it
 * `reason`, as they do for `CoreException`: a field called `message` would
 * collide with `Throwable.message` (see `crates/mobile/uniffi.toml`).
 */
internal fun teamProblem(e: Throwable): TeamProblem {
    fun said(text: String): String? = text.takeIf { it.isNotBlank() }
    teamReadOnlyError(e)?.let { return TeamProblem("You can only read this chat", it) }
    return when (e) {
        is TeamException.Refused -> TeamProblem(teamRefusalLabel(e.what), teamRefusalDetail(e.what, e.reason))
        is TeamException.Rejected -> TeamProblem(teamRefusalLabel(e.what), teamRefusalDetail(e.what, e.reason))
        is TeamException.Unanswered -> TeamProblem("No answer from the team", "Nothing was sent. Try again when you're connected.")
        is TeamException.ClosedOut -> TeamProblem("You're no longer in this team", said(e.reason))
        is TeamException.NoTeam -> TeamProblem("This team is no longer here", null)
        is TeamException.NotFound -> TeamProblem("This is no longer there", "The list shows what the team has now.")
        is TeamException.InvalidArgument -> TeamProblem("That can't be used", said(e.reason))
        is TeamException.Network -> TeamProblem("Couldn't reach the team", said(e.reason))
        is TeamException.Auth -> TeamProblem("Sign in again", said(e.reason))
        is TeamException.Internal -> TeamProblem("Something went wrong", said(e.reason))
        else -> TeamProblem("Couldn't do that", "Try again.")
    }
}

/** Asks something of a team; what it refused or didn't answer goes to `failed`. */
internal suspend fun askTeam(failed: (TeamProblem) -> Unit, ask: suspend () -> Unit) {
    try {
        ask()
    } catch (e: kotlin.coroutines.cancellation.CancellationException) {
        throw e
    } catch (e: Exception) {
        Log.w("Wavex", "team: asked and not done", e)
        failed(teamProblem(e))
    }
}

/** Says what a team refused. By now the page behind it shows what the team has. */
@Composable
fun TeamProblemDialog(problem: TeamProblem, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { ZIcon(ZIcons.Warning, null) },
        title = { Text(problem.title) },
        text = problem.detail?.let { { Text(it) } },
        confirmButton = { TextButton(onClick = onDismiss) { Text("OK") } },
    )
}

/** In place of the composer, in a chat that is only read. */
@Composable
fun TeamReadOnlyNote(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        modifier = modifier.fillMaxWidth().padding(horizontal = 28.dp, vertical = 16.dp),
    )
}

/** The teams' sections, after the person's own agents on the Agents page. */
internal fun LazyListScope.teamAgentSections(sections: List<TeamSection>, onOpen: (orgId: String, agentId: String) -> Unit) {
    for (section in sections) {
        cloudSection(section.title, footer = if (section.stale) TEAM_UNSYNCED else null, key = "team-${section.orgId}") {
            val closed = section.closedOut
            if (closed != null) {
                CloudRow(0, 1, closed, leading = { IconTile(ZIcons.Info) })
            } else {
                section.agents.forEachIndexed { i, agent ->
                    TeamAgentRow(agent, i, section.agents.size) { onOpen(section.orgId, agent.id) }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun TeamAgentRow(agent: TeamAgentView, index: Int, count: Int, onClick: () -> Unit) {
    val role = agent.role
    SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = { AgentAvatar(agent.name, agent.emoji, agent.image, agent.hue, 48.dp) },
        supportingContent = {
            Column {
                if (role != null) Text(role, maxLines = 1, overflow = TextOverflow.Ellipsis)
                TeamStatusLine(agent)
            }
        },
        trailingContent = { Chevron() },
    ) { Text(agent.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

/** How the agent is doing. Where its machine is, a member isn't told. */
@Composable
private fun TeamStatusLine(agent: TeamAgentView, style: TextStyle = LocalTextStyle.current, color: Color = Color.Unspecified) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(agentStatusColor(agent.status)))
        Spacer(Modifier.width(6.dp))
        Text(teamStatusLabel(agent), style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun chatIndicatorColor(indicator: ChatIndicator): Color = when (indicator) {
    ChatIndicator.WORKING, ChatIndicator.WAITING -> MaterialTheme.colorScheme.primary
    ChatIndicator.AWAITING_INPUT -> warningColor()
    ChatIndicator.ERRORED -> MaterialTheme.colorScheme.error
    ChatIndicator.COMPLETED -> successColor()
    ChatIndicator.IDLE -> MaterialTheme.colorScheme.outlineVariant
}

/**
 * One of a team's agents, as a member of the team may know it: who it is,
 * the member's own chats with it, and whether it may read the member's
 * connected accounts. Nothing here edits the agent, runs it or calls it;
 * that stays with the team's admins on the desktop.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun TeamAgentScreen(
    model: AppModel,
    orgId: String,
    agentId: String,
    onBack: () -> Unit,
    onOpenChat: (String) -> Unit,
) {
    val teams by model.teams.collectAsState()
    // The team is asked again whenever its page opens.
    LaunchedEffect(orgId, agentId) { model.askTeams() }
    val team = teams.firstOrNull { it.orgId == orgId }
    val agent = team?.agents?.firstOrNull { it.id == agentId }
    val gone = when {
        team == null -> "This team is no longer here."
        teamClosedOut(team) != null -> teamClosedOut(team)
        agent == null -> "This agent is no longer shared with you."
        else -> null
    }
    if (team == null || agent == null || gone != null) {
        CloudPage("Agent", null, onBack) {
            item("gone") {
                Text(
                    gone ?: "This agent is no longer shared with you.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
        }
        return
    }

    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    var starting by remember(agentId) { mutableStateOf(false) }
    // What the switch was moved to while the team is still being asked.
    var consentAsked by remember(agentId) { mutableStateOf<Boolean?>(null) }
    var problem by remember { mutableStateOf<TeamProblem?>(null) }
    var renaming by remember { mutableStateOf<TeamChatView?>(null) }
    // A chat that can't be opened, said why; and a chat about to be deleted.
    var closed by remember { mutableStateOf<TeamChatView?>(null) }
    var deleting by remember { mutableStateOf<TeamChatView?>(null) }
    val chats = remember(agent) { teamChats(agent) }
    val list = rememberLazyListState()

    fun start() {
        if (starting) return
        starting = true
        scope.launch {
            try {
                askTeam({ problem = it }) { onOpenChat(model.startTeamChat(orgId, agentId)) }
            } finally {
                starting = false
            }
        }
    }

    // A yes is for the apps the switch showed and no other; a no takes all of it back.
    fun consent(on: Boolean, apps: List<String>) {
        if (consentAsked != null) return
        consentAsked = on
        scope.launch {
            try {
                askTeam({ problem = it }) {
                    if (on) model.consentToTeamApps(orgId, agentId, apps) else model.setTeamConsent(orgId, agentId, false)
                }
            } finally {
                // The switch goes back to what the team has, done or not.
                consentAsked = null
            }
        }
    }

    // Lets the agent read the apps it was given since the member's yes: those the row showed, no other.
    fun allow(apps: List<String>) {
        if (consentAsked != null || apps.isEmpty()) return
        consentAsked = true
        scope.launch {
            try {
                askTeam({ problem = it }) { model.consentToTeamApps(orgId, agentId, apps) }
            } finally {
                consentAsked = null
            }
        }
    }

    fun archive(chat: TeamChatView, archived: Boolean) {
        scope.launch { askTeam({ problem = it }) { model.archiveTeamChat(orgId, chat.id, archived) } }
    }

    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = {
            refreshing = true
            scope.launch {
                // The team answers through its listener; the pull only asks.
                model.askTeams()
                delay(600)
                refreshing = false
            }
        },
        modifier = Modifier.fillMaxSize(),
    ) {
        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
            LazyColumn(
                state = list,
                contentPadding = PaddingValues(
                    top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp,
                    bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 32.dp,
                ),
                modifier = Modifier.fillMaxSize(),
            ) {
                item("back") {
                    Box(Modifier.padding(start = 12.dp, top = 4.dp)) {
                        TonalCircleButton(ZIcons.Back, "Back", onClick = onBack, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                    }
                }
                item("header") { TeamAgentHeader(agent, teamName(team), team.synced) }
                item("start") {
                    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp)) {
                        if (agent.canChat) {
                            CloudRow(
                                0, 1,
                                if (starting) "Starting a chat…" else "Start a chat",
                                leading = { IconTile(ZIcons.Plus) },
                                enabled = !starting,
                                onClick = ::start,
                            )
                        } else {
                            CloudRow(0, 1, teamStanding(agent) ?: "View only", teamNoChat(agent), leading = { IconTile(ZIcons.Info) })
                        }
                    }
                }
                // An agent that was archived or has no device keeps its chats, to read.
                if (agent.canChat || agent.chats.isNotEmpty()) {
                    cloudSection("Your chats", key = "team-chats") {
                        if (chats.open.isEmpty()) {
                            CloudRow(0, 1, "No chats yet")
                        } else {
                            TeamChatRows(chats.open, agent, onOpenChat, onRename = { renaming = it }, onArchive = ::archive, onClosed = { closed = it }, onDelete = { deleting = it })
                        }
                    }
                    if (chats.archived.isNotEmpty()) {
                        cloudSection("Archived", key = "team-archived") {
                            TeamChatRows(chats.archived, agent, onOpenChat, onRename = { renaming = it }, onArchive = ::archive, onClosed = { closed = it }, onDelete = { deleting = it })
                        }
                    }
                }
                // The apps it may read are told to everyone the agent is shown to;
                // the yes is asked only of a member who may use it.
                if (teamMayConsent(agent)) {
                    cloudSection("Connected accounts", footer = teamConsentNote(agent), key = "team-accounts") {
                        val on = consentAsked ?: agent.consented
                        val waiting = consentAsked != null
                        val shown = teamConsentApps(agent)
                        val fresh = if (agent.consented) agent.unconsentedApps else emptyList()
                        val rows = if (fresh.isEmpty()) 1 else 2
                        SegmentedListItem(
                            onClick = { consent(!on, shown) },
                            enabled = !waiting,
                            shapes = segmentedShapes(0, rows),
                            colors = ListItemDefaults.segmentedColors(containerColor = cardColor(), disabledContainerColor = cardColor()),
                            leadingContent = { IconTile(ZIcons.Link) },
                            supportingContent = { Text(teamAppList(shown)) },
                            trailingContent = { Switch(on, { consent(it, shown) }, enabled = !waiting) },
                        ) { Text("May read my connected accounts") }
                        if (fresh.isNotEmpty()) {
                            CloudRow(
                                1, rows,
                                TEAM_NEW_SINCE,
                                teamAppList(fresh),
                                leading = { IconTile(ZIcons.Info) },
                                trailing = { TextButton(onClick = { allow(fresh) }, enabled = !waiting) { Text("Allow") } },
                            )
                        }
                    }
                } else {
                    cloudSection("Connected accounts", key = "team-accounts") {
                        CloudRow(0, 1, "Apps it may read", teamAppList(agent.integrations), leading = { IconTile(ZIcons.Info) })
                    }
                }
            }
            StatusBarScrim(list)
        }
    }

    renaming?.let { chat ->
        TextPromptDialog(
            "Rename chat",
            if (chat.hasTitle) chat.title else "",
            "Rename",
            ZIcons.Rename,
            onDismiss = { renaming = null },
            onConfirm = { title ->
                renaming = null
                val name = title.trim()
                if (name.isNotEmpty()) scope.launch { askTeam({ problem = it }) { model.renameTeamChat(orgId, chat.id, name) } }
            },
        )
    }
    closed?.let { chat ->
        AlertDialog(
            onDismissRequest = { closed = null },
            icon = { ZIcon(ZIcons.Info, null) },
            title = { Text(teamChatTitle(chat)) },
            text = { Text(teamNoRight(agent.name)) },
            confirmButton = {
                Row {
                    TextButton(onClick = {
                        closed = null
                        deleting = chat
                    }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
                    TextButton(onClick = {
                        closed = null
                        archive(chat, !chat.archived)
                    }) { Text(if (chat.archived) "Unarchive" else "Archive") }
                }
            },
            dismissButton = { TextButton(onClick = { closed = null }) { Text("Cancel") } },
        )
    }
    deleting?.let { chat ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text("Delete chat?") },
            text = { Text("“${teamChatTitle(chat)}” will be permanently deleted. This can’t be undone.") },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    scope.launch { askTeam({ problem = it }) { model.deleteTeamChat(orgId, chat.id) } }
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
    problem?.let { TeamProblemDialog(it) { problem = null } }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun TeamAgentHeader(agent: TeamAgentView, team: String, synced: Boolean) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().padding(start = 24.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AgentAvatar(agent.name, agent.emoji, agent.image, agent.hue, 72.dp)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Text(agent.name, style = MaterialTheme.typography.headlineSmallEmphasized, maxLines = 1, overflow = TextOverflow.Ellipsis)
            agent.role?.let { Text(it, style = MaterialTheme.typography.bodyLarge, color = muted) }
            Spacer(Modifier.height(4.dp))
            TeamStatusLine(agent, MaterialTheme.typography.bodyMedium, muted)
            Text(if (synced) team else "$team · $TEAM_UNSYNCED", style = MaterialTheme.typography.bodyMedium, color = muted)
        }
    }
}

/**
 * The member's chats with the agent, thread by thread. Only a chat of their
 * own can be renamed or put away; one the agent started is read, nothing more.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ColumnScope.TeamChatRows(
    chats: List<TeamChatView>,
    agent: TeamAgentView,
    onOpenChat: (String) -> Unit,
    onRename: (TeamChatView) -> Unit,
    onArchive: (TeamChatView, Boolean) -> Unit,
    onClosed: (TeamChatView) -> Unit,
    onDelete: (TeamChatView) -> Unit,
) {
    chats.forEachIndexed { i, chat ->
        var menu by remember(chat.id) { mutableStateOf(false) }
        // One put away by itself, without its thread here, says where it came from instead.
        val loose = teamChatIsLoose(chat, chats)
        val detail = if (loose) teamLooseChatDetail(chat, agent) else teamChatDetail(chat, agent)
        // One whose agent the member may not use isn't opened: it says why instead.
        val shut = teamChatIsClosed(chat)
        SegmentedListItem(
            onClick = { if (shut) onClosed(chat) else onOpenChat(chat.id) },
            shapes = segmentedShapes(i, chats.size),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // A chat the agent started sits under the chat it came from.
                    if (teamChatIsStarted(chat) && !loose) Spacer(Modifier.width(20.dp))
                    Box(Modifier.size(8.dp).clip(CircleShape).background(chatIndicatorColor(chat.indicator)))
                }
            },
            supportingContent = detail?.let { { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis) } },
            trailingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (chat.timeLabel.isNotBlank()) {
                        Text(chat.timeLabel, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.outline)
                    }
                    if (!chat.readOnly || shut) {
                        Box {
                            IconButton(onClick = { menu = true }, modifier = Modifier.size(40.dp)) {
                                ZIcon(ZIcons.More, "More", Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            val archiving = if (chat.archived) {
                                MenuAction("Unarchive", ZIcons.Unarchive) { onArchive(chat, false) }
                            } else {
                                MenuAction("Archive", ZIcons.Archive) { onArchive(chat, true) }
                            }
                            GroupedActionMenu(
                                menu,
                                { menu = false },
                                if (shut) {
                                    listOf(listOf(archiving), listOf(MenuAction("Delete", ZIcons.Delete, destructive = true) { onDelete(chat) }))
                                } else {
                                    listOf(listOf(MenuAction("Rename", ZIcons.Rename) { onRename(chat) }, archiving))
                                },
                            )
                        }
                    } else {
                        Spacer(Modifier.width(8.dp))
                        Chevron()
                    }
                }
            },
        ) {
            Text(
                teamChatTitle(chat),
                fontWeight = if (chat.unseen) FontWeight.SemiBold else null,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
