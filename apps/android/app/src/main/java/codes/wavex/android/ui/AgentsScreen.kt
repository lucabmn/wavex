package codes.wavex.android.ui

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.LocalDarkTheme
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.wavex_core.AgentChangeKind
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentStatus
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.AgentsView
import uniffi.wavex_core.NeedsYouItem
import uniffi.wavex_core.NeedsYouKind
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL

class AgentSection(val id: String, val title: String, val agents: List<AgentView>)

internal fun agentSections(view: AgentsView): List<AgentSection> {
    val out = ArrayList<AgentSection>()
    val chief = view.agents.firstOrNull { it.chief }
    if (chief != null) out += AgentSection("chief", "Chief", listOf(chief))
    val byId = view.agents.associateBy { it.id }
    val grouped = HashSet<String>()
    var groups = 0
    for (group in view.groups) {
        val members = group.agentIds.mapNotNull { byId[it] }
        members.forEach { grouped += it.id }
        val shown = members.filter { !it.chief }
        if (shown.isEmpty()) continue
        out += AgentSection("group:${group.id}", group.name.ifBlank { "Group" }, shown)
        groups++
    }
    val rest = view.agents.filter { !it.chief && it.id !in grouped }
    if (rest.isNotEmpty()) out += AgentSection("rest", if (groups > 0) "No group" else "Agents", rest)
    return out
}

internal fun agentStatusLabel(status: AgentStatus): String = when (status) {
    AgentStatus.NEEDS_YOU -> "Needs you"
    AgentStatus.FAILED -> "Failed"
    AgentStatus.WORKING -> "Working"
    AgentStatus.DONE -> "Done"
    AgentStatus.IDLE -> "Idle"
    AgentStatus.ASLEEP -> "Asleep"
    AgentStatus.OFFLINE -> "Offline"
}

internal fun agentPlaceLabel(agent: AgentView): String {
    val home = agent.homeDeviceName ?: "Unknown device"
    return when (agent.place) {
        AgentPlace.HOST -> "On $home"
        AgentPlace.SANDBOX -> "Sandbox on $home"
        AgentPlace.CLOUD -> "Cloud, from $home"
        AgentPlace.UNKNOWN -> home
    }
}

internal fun needsTitle(item: NeedsYouItem): String {
    if (item.kind == NeedsYouKind.MCP_REQUEST) return mcpTitle(item)
    if (item.kind != NeedsYouKind.AGENT_REQUEST) return item.title
    return when (item.request?.change) {
        AgentChangeKind.CREATE -> "Add agent “${item.title}”"
        AgentChangeKind.UPDATE -> "Change agent “${item.title}”"
        AgentChangeKind.ARCHIVE -> "Archive agent “${item.title}”"
        AgentChangeKind.ALLOW_INTEGRATION -> "Let “${item.title}” use ${item.request?.appName ?: item.request?.app ?: "an integration"}"
        AgentChangeKind.ALLOW_MCP_SERVER -> "Let “${item.title}” use the MCP server ${item.request?.serverId ?: ""}".trimEnd()
        AgentChangeKind.DELETE -> "Delete agent “${item.title}”"
        null -> item.title
    }
}

// What deleting an agent takes for good, said where a request to delete one
// is answered, as on the desktop (`agents.requests.delete_note`).
internal const val DELETE_REQUEST_NOTE =
    "Deleting this agent permanently removes its settings and any sandbox or Cloud machine, including all files on that machine. Cloud charges stop when deletion completes."

internal fun needsDetail(item: NeedsYouItem): String = listOfNotNull(
    item.agentName,
    if (item.kind == NeedsYouKind.INTEGRATION_REQUEST) item.request?.let { it.appName ?: it.app } else null,
    if (item.kind == NeedsYouKind.MCP_REQUEST) item.request?.deviceName?.let { "On $it" } else null,
    when (item.kind) {
        NeedsYouKind.INTEGRATION_REQUEST, NeedsYouKind.AGENT_REQUEST, NeedsYouKind.MCP_REQUEST -> "Needs approval"
        NeedsYouKind.ASKS -> "Asks you"
        NeedsYouKind.FAILED -> "Failed"
        NeedsYouKind.DONE -> "Finished"
    },
    if (item.main) "Main chat" else null,
).joinToString(" · ")

enum class NeedsDone { DISMISS, SEEN }

internal fun needsDone(item: NeedsYouItem): NeedsDone? = when {
    item.request != null || item.chatId == null -> null
    item.note != null -> NeedsDone.DISMISS
    item.kind == NeedsYouKind.FAILED || item.kind == NeedsYouKind.DONE -> NeedsDone.SEEN
    else -> null
}

private val AGENT_HUES = mapOf(
    "gray" to 0xFF909097,
    "red" to 0xFFE4605B,
    "orange" to 0xFFE07434,
    "amber" to 0xFFD68D0A,
    "yellow" to 0xFFC6A81C,
    "lime" to 0xFF86B241,
    "green" to 0xFF4DAE60,
    "emerald" to 0xFF27AC7A,
    "teal" to 0xFF18AA99,
    "cyan" to 0xFF09A6B7,
    "sky" to 0xFF149DD2,
    "blue" to 0xFF4B8FF3,
    "indigo" to 0xFF7584F4,
    "violet" to 0xFF9579EE,
    "purple" to 0xFFA971E3,
    "fuchsia" to 0xFFC367C9,
    "pink" to 0xFFD6629E,
    "rose" to 0xFFE25E76,
)

internal fun agentHue(hue: String): Color = Color(AGENT_HUES[hue] ?: 0xFF909097)

@Composable
fun agentStatusColor(status: AgentStatus): Color = when (status) {
    AgentStatus.NEEDS_YOU -> warningColor()
    AgentStatus.FAILED -> MaterialTheme.colorScheme.error
    AgentStatus.WORKING -> MaterialTheme.colorScheme.primary
    AgentStatus.DONE -> successColor()
    AgentStatus.IDLE, AgentStatus.ASLEEP, AgentStatus.OFFLINE -> MaterialTheme.colorScheme.outlineVariant
}

@Composable
fun AgentsHeaderButton(model: AppModel, onClick: () -> Unit) {
    val needs by model.needsYou.collectAsState()
    val urgent = needs?.urgentCount?.toInt() ?: 0
    IconButton(onClick = onClick, modifier = Modifier.size(40.dp)) {
        BadgedBox(
            badge = {
                if (urgent > 0) Badge(containerColor = MaterialTheme.colorScheme.primary) { Text(if (urgent > 99) "99+" else "$urgent") }
            },
        ) {
            ZIcon(ZIcons.Bot, if (urgent > 0) "Agents, $urgent need you" else "Agents", Modifier.size(24.dp))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentsScreen(
    model: AppModel,
    /** None when the page is a tab of its own. */
    onBack: (() -> Unit)?,
    onOpenAgent: (String) -> Unit,
    onOpenRequest: (String) -> Unit,
    onOpenChat: (String) -> Unit,
    onOpenTeamAgent: (orgId: String, agentId: String) -> Unit = { _, _ -> },
    onNewAgent: () -> Unit = {},
    onOpenGroups: () -> Unit = {},
) {
    val agents by model.agents.collectAsState()
    val needs by model.needsYou.collectAsState()
    val problems by model.requestProblems.collectAsState()
    // A team's agents come after the person's own, under the team's name,
    // and are asked for again whenever the page opens.
    val teams by model.teams.collectAsState()
    val teamRows = remember(teams) { teamSections(teams) }
    LaunchedEffect(model) { model.askTeams() }
    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    DisposableEffect(model) {
        model.watchRequests()
        onDispose { model.unwatchRequests() }
    }
    val live = agents?.agents.orEmpty()
    val shelved = agents?.archived.orEmpty()
    val waiting = needs?.items.orEmpty()
    val sections = remember(agents) { agents?.let(::agentSections).orEmpty() }

    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = {
            refreshing = true
            scope.launch {
                model.askTeams()
                model.refreshRequests(force = true)
                model.refresh()
                refreshing = false
            }
        },
        modifier = Modifier.fillMaxSize(),
    ) {
        CloudPage(
            "Agents",
            null,
            onBack,
            // As a tab, the tab bar under it keeps clear of the navigation bar.
            bottomInset = onBack != null,
            actions = {
                TonalCircleButton(ZIcons.Folder, "Groups", onClick = onOpenGroups)
                Spacer(Modifier.width(8.dp))
                TonalCircleButton(ZIcons.Plus, "New agent", onClick = onNewAgent)
            },
        ) {
            if (live.isEmpty() && waiting.isEmpty() && shelved.isEmpty()) {
                if (teamRows.isEmpty()) item("empty") { AgentsEmpty() }
            } else {
                if (waiting.isNotEmpty()) {
                    cloudSection("Needs you", key = "needs") {
                        waiting.forEachIndexed { i, item -> NeedsRow(model, item, problems[item.id], i, waiting.size, onOpenRequest, onOpenChat) }
                    }
                }
                for (section in sections) {
                    cloudSection(section.title, key = "agents-${section.id}") {
                        section.agents.forEachIndexed { i, agent -> AgentRow(agent, i, section.agents.size) { onOpenAgent(agent.id) } }
                    }
                }
                if (shelved.isNotEmpty()) {
                    cloudSection("Archived", key = "agents-archived") {
                        shelved.forEachIndexed { i, agent ->
                            AgentRow(
                                agent, i, shelved.size,
                                trailing = {
                                    val owner by model.client.collectAsState()
                                    val ready = agent.place != AgentPlace.CLOUD || cloudHomeReady(model, agent.homeDeviceId)
                                    TextButton(enabled = ready, onClick = {
                                        val client = owner
                                        scope.launch { if (client === model.client.value) bringBack(model, agent) }
                                    }) { Text("Bring back") }
                                },
                            ) { onOpenAgent(agent.id) }
                        }
                    }
                }
            }
            teamAgentSections(teamRows, onOpenTeamAgent)
        }
    }
}

@Composable
private fun AgentsEmpty() {
    Column(Modifier.fillMaxWidth().padding(48.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ZIcon(ZIcons.Bot, null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(12.dp))
        Text("No agents yet", style = MaterialTheme.typography.titleLarge)
        Spacer(Modifier.height(8.dp))
        Text(
            "Create one here or in Wavex on your computer. They show up here with what they need from you.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun NeedsRow(
    model: AppModel,
    item: NeedsYouItem,
    problem: String?,
    index: Int,
    count: Int,
    onOpenRequest: (String) -> Unit,
    onOpenChat: (String) -> Unit,
) {
    val done = needsDone(item)
    val chat = item.chatId
    // Why the last answer couldn't be given stands in for the agent's reason.
    val note = problem ?: item.note
    val open: (() -> Unit)? = when {
        item.request != null -> ({ onOpenRequest(item.id) })
        chat != null -> ({ onOpenChat(chat) })
        else -> null
    }
    SegmentedListItem(
        onClick = { open?.invoke() },
        enabled = open != null,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor(), disabledContainerColor = cardColor()),
        leadingContent = { NeedsTile(item.kind) },
        supportingContent = {
            Column {
                Text(needsDetail(item), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (note != null) Text(note, maxLines = 3, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurface)
            }
        },
        trailingContent = {
            if (done != null && chat != null) {
                TextButton(onClick = { if (done == NeedsDone.DISMISS) model.dismissNeeds(chat) else model.markSeen(chat) }) { Text("Done") }
            } else {
                Chevron()
            }
        },
    ) { Text(needsTitle(item), maxLines = 2, overflow = TextOverflow.Ellipsis) }
}

@Composable
private fun NeedsTile(kind: NeedsYouKind) {
    when (kind) {
        NeedsYouKind.INTEGRATION_REQUEST, NeedsYouKind.AGENT_REQUEST -> IconTile(ZIcons.StatusApproval)
        NeedsYouKind.MCP_REQUEST -> IconTile(ZIcons.Server)
        NeedsYouKind.ASKS -> IconTile(ZIcons.StatusInput)
        NeedsYouKind.FAILED -> IconTile(ZIcons.Warning, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer)
        NeedsYouKind.DONE -> IconTile(ZIcons.Check)
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun AgentRow(
    agent: AgentView,
    index: Int,
    count: Int,
    trailing: @Composable () -> Unit = { Chevron() },
    onClick: () -> Unit,
) {
    val role = agent.role
    SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = { AgentAvatar(agent, 48.dp) },
        supportingContent = {
            Column {
                if (role != null) Text(role, maxLines = 1, overflow = TextOverflow.Ellipsis)
                AgentStatusLine(agent)
            }
        },
        trailingContent = trailing,
    ) { AgentName(agent, MaterialTheme.typography.titleMedium) }
}

/** Brings an archived agent back with its main chat, or says why not. */
internal suspend fun bringBack(model: AppModel, agent: AgentView) {
    val client = model.client.value ?: return
    try {
        if (agent.place == AgentPlace.CLOUD) {
            if (model.sameCloudAgent(client, agent)) client.setCloudAgentArchived(agent.homeDeviceId, agent.id, false)
        } else model.setAgentArchived(agent.id, false)
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (e: Exception) {
        if (model.client.value === client) model.toast("Couldn't bring the agent back: ${agentsProblem(e)}")
    }
}

@Composable
fun AgentName(agent: AgentView, style: TextStyle) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(agent.name, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        if (agent.chief) {
            Spacer(Modifier.width(8.dp))
            AgentTag("Chief")
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun AgentTag(text: String) {
    val tone = MaterialTheme.colorScheme.primary
    Surface(shape = RoundedCornerShape(8.dp), color = tone.copy(alpha = 0.12f), contentColor = tone) {
        Text(text, style = MaterialTheme.typography.labelMediumEmphasized, maxLines = 1, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
    }
}

@Composable
fun AgentStatusLine(agent: AgentView, style: TextStyle = LocalTextStyle.current, color: Color = Color.Unspecified) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(agentStatusColor(agent.status)))
        Spacer(Modifier.width(6.dp))
        Text(
            "${agentStatusLabel(agent.status)} · ${agentPlaceLabel(agent)}",
            style = style,
            color = color,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun AgentAvatar(agent: AgentView, size: Dp = 48.dp) = AgentAvatar(agent.name, agent.emoji, agent.image, agent.hue, size)

/** The face of an agent, the person's own or a team's. */
@Composable
fun AgentAvatar(name: String, emoji: String?, image: String?, hue: String, size: Dp = 48.dp) {
    val tone = agentHue(hue)
    val picture = image?.let { rememberAgentImage(it) }
    Box(
        Modifier.size(size).clip(CircleShape).background(tone.copy(alpha = if (LocalDarkTheme.current) 0.24f else 0.16f)),
        contentAlignment = Alignment.Center,
    ) {
        val centered = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both)
        when {
            emoji != null -> {
                val fontSize = (size.value * 0.5f).sp
                Text(emoji, fontSize = fontSize, maxLines = 1, style = TextStyle(lineHeight = fontSize, lineHeightStyle = centered))
            }
            picture != null -> Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else -> {
                val fontSize = (size.value * 0.42f).sp
                Text(
                    name.trim().take(1).uppercase().ifEmpty { "A" },
                    color = tone,
                    fontWeight = FontWeight.SemiBold,
                    fontSize = fontSize,
                    style = TextStyle(lineHeight = fontSize, lineHeightStyle = centered),
                )
            }
        }
    }
}

private val agentImages by lazy { LruCache<String, ImageBitmap>(32) }
private const val MAX_AGENT_IMAGE_BYTES = 4 * 1024 * 1024

@Composable
private fun rememberAgentImage(url: String): ImageBitmap? {
    var image by remember(url) { mutableStateOf<ImageBitmap?>(agentImages.get(url)) }
    LaunchedEffect(url) {
        if (image != null) return@LaunchedEffect
        val loaded = withContext(Dispatchers.IO) { runCatching { fetchAgentImage(url) }.getOrNull() } ?: return@LaunchedEffect
        agentImages.put(url, loaded)
        image = loaded
    }
    return image
}

private fun fetchAgentImage(url: String): ImageBitmap? {
    if (!url.startsWith("https://")) return null
    val connection = URL(url).openConnection() as HttpURLConnection
    connection.connectTimeout = 10_000
    connection.readTimeout = 10_000
    try {
        val bytes = connection.inputStream.use { input ->
            val out = ByteArrayOutputStream()
            val buffer = ByteArray(16 * 1024)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                out.write(buffer, 0, read)
                if (out.size() > MAX_AGENT_IMAGE_BYTES) return null
            }
            out.toByteArray()
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        var sample = 1
        while (maxOf(bounds.outWidth, bounds.outHeight) / sample > 512) sample *= 2
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
    } finally {
        connection.disconnect()
    }
}
