package codes.wavex.android.ui

import android.util.Log
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.unit.dp
import codes.wavex.android.R
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import codes.wavex.android.voice.AgentLine
import codes.wavex.android.voice.VoiceHostPicker
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.CoreException
import uniffi.wavex_core.DeviceView
import uniffi.wavex_core.TaskLane
import uniffi.wavex_core.relativeTimeLabel

private val TASK_LANES = listOf(
    TaskLane.TODO to "To do",
    TaskLane.DOING to "In progress",
    TaskLane.WAITING to "Waiting for you",
    TaskLane.BLOCKED to "Blocked",
    TaskLane.DONE to "Done",
)

internal fun openTasksLabel(count: UInt): String? = when (count) {
    0u -> null
    1u -> "1 open task"
    else -> "$count open tasks"
}

/** Who a running call is with: all of a call that this page shows. */
private data class OnLine(val live: Boolean = false, val agentId: String? = null, val name: String = "")

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentScreen(
    model: AppModel,
    agentId: String,
    onBack: () -> Unit,
    onOpenChat: (String) -> Unit,
    onOpenVoiceSettings: () -> Unit = {},
    onEdit: () -> Unit = {},
) {
    val agents by model.agents.collectAsState()
    val agent = agents?.let { view -> (view.agents + view.archived).firstOrNull { it.id == agentId } }
    if (agent == null) {
        CloudPage("Agent", null, onBack) {
            item("gone") {
                Text(
                    "This agent is gone.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
        }
        return
    }

    val client by model.client.collectAsState()
    val cloud = agent.place == uniffi.wavex_core.AgentPlace.CLOUD
    val unlocked = !cloud || cloudHomeReady(model, agent.homeDeviceId)
    val assigned = !cloud || agent.runDeviceId.isNotBlank()
    var changing by remember(client, agentId) { mutableStateOf(false) }
    var text by rememberSaveable(agentId) { mutableStateOf("") }
    var problem by remember(agentId) { mutableStateOf<String?>(null) }
    val mainChat = agent.mainChatId
    val canWrite = mainChat != null && !agent.archived
    val now = remember(agent) { System.currentTimeMillis() }
    val list = rememberLazyListState()

    // A call reports many times a second; the page only cares who is on it.
    val voice = model.voice
    val devices by voice.devices.collectAsState()
    val selectedHost by voice.selectedHost.collectAsState()
    val onLine by remember(voice) {
        voice.snapshot.map { OnLine(it.live, it.callee?.id, it.calleeName) }.distinctUntilChanged()
    }.collectAsState(OnLine())
    val line = remember(agent.id, agent.name, devices, selectedHost, onLine) { voice.line(agent) }
    var choosing by remember(agentId) { mutableStateOf<List<DeviceView>?>(null) }
    var menu by remember(agentId) { mutableStateOf(false) }
    var sandboxMenu by remember(client, agentId, agent.sandbox?.keeperDeviceId, agent.sandbox?.deviceId) { mutableStateOf(false) }
    var asking by remember(client, agentId, agent.place, agent.homeDeviceId, agent.runDeviceId, agent.archived, unlocked) { mutableStateOf<Asking?>(null) }
    var moving by remember(agentId) { mutableStateOf<String?>(null) }
    // A new main chat being asked for, and the home device's no to it.
    var continuing by remember(agentId) { mutableStateOf(false) }
    var refused by remember(agentId) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    fun changeCloud(archive: Boolean?) {
        val owner = client ?: return
        if (changing || !unlocked || !model.sameCloudAgent(owner, agent)) return
        changing = true
        scope.launch {
            try {
                if (!model.sameCloudAgent(owner, agent)) return@launch
                if (archive == null) {
                    owner.deleteCloudAgent(agent.homeDeviceId, agent.id)
                    if (model.client.value === owner) onBack()
                } else owner.setCloudAgentArchived(agent.homeDeviceId, agent.id, archive)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (model.client.value === owner) model.toast(agentsProblem(e))
            } finally {
                changing = false
            }
        }
    }

    fun setArchived(archived: Boolean) {
        if (cloud) return changeCloud(archived)
        try {
            model.setAgentArchived(agent.id, archived)
        } catch (e: Exception) {
            Log.w("Wavex", "archive agent failed", e)
            val what = if (archived) "Couldn't archive the agent" else "Couldn't bring the agent back"
            model.toast("$what: ${agentsProblem(e)}")
        }
    }

    fun delete() {
        if (cloud) return changeCloud(null)
        try {
            model.deleteAgent(agent.id)
            onBack()
        } catch (e: Exception) {
            Log.w("Wavex", "delete agent failed", e)
            model.toast("Couldn't delete the agent: ${agentsProblem(e)}")
        }
    }

    fun continueMainChat() {
        if (continuing) return
        continuing = true
        scope.launch {
            try {
                onOpenChat(model.archiveAndContinueMainChat(agent.id))
            } catch (e: Exception) {
                Log.w("Wavex", "archive and continue failed", e)
                refused = continueProblem(e)
            } finally {
                continuing = false
            }
        }
    }

    fun createTask(title: String) {
        try {
            onOpenChat(model.createAgentTask(agent.id, title.trim().ifEmpty { null }))
        } catch (e: Exception) {
            Log.w("Wavex", "create task failed", e)
            model.toast("Couldn't create the task: ${agentsProblem(e)}")
        }
    }

    fun move(chatId: String, lane: TaskLane) {
        try {
            model.moveTask(chatId, lane)
        } catch (e: Exception) {
            Log.w("Wavex", "move task failed", e)
            model.toast("Couldn't move the task: ${agentsProblem(e)}")
        }
    }

    fun send() {
        val body = text.trim()
        if (body.isEmpty()) return
        problem = try {
            model.messageAgent(agent.id, body)
            text = ""
            model.toast("Sent to ${agent.name}")
            null
        } catch (e: CoreException.NotFound) {
            "${agent.name} has no main chat yet."
        } catch (e: CoreException.InvalidArgument) {
            "${agent.name} is archived."
        } catch (e: Exception) {
            "Couldn't send. Try again."
        }
    }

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
                Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TonalCircleButton(ZIcons.Back, "Back", onClick = onBack, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                    Spacer(Modifier.weight(1f))
                    TextButton(onClick = onEdit, enabled = unlocked && !changing) { Text("Edit") }
                    Spacer(Modifier.width(4.dp))
                    if (unlocked && !changing) Box {
                        TonalCircleButton(ZIcons.More, "More", onClick = { menu = true }, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                        // A sandbox agent's machine: started, stopped or made
                        // anew by the computer that keeps it.
                        val sandbox = agent.sandbox
                        val machine = sandbox?.deviceId?.takeIf { !agent.archived }
                        ActionMenu(
                            menu,
                            onDismiss = { menu = false },
                            listOfNotNull(
                                if (sandbox != null && machine != null) MenuAction("Sandbox…", ZIcons.Refresh) { sandboxMenu = true } else null,
                                // The person's own agent carries on in a new main chat;
                                // the old one stays, archived, to read.
                                if (canWrite && !continuing) MenuAction(CONTINUE_MENU, ZIcons.Refresh) { asking = Asking.Continue } else null,
                                if (agent.archived) {
                                    MenuAction("Bring back", ZIcons.Unarchive) { setArchived(false) }
                                } else {
                                    MenuAction("Archive", ZIcons.Archive) { asking = Asking.Archive }
                                },
                                MenuAction("Delete", ZIcons.Delete, destructive = true) { asking = Asking.Delete },
                            ),
                        )
                        if (sandbox != null && machine != null) {
                            SandboxMenu(
                                model, sandbox.keeperDeviceId, sandbox.keeperDeviceName ?: sandbox.keeperDeviceId, machine,
                                open = sandboxMenu, onDismiss = { sandboxMenu = false },
                            )
                        }
                    }
                }
            }
            item("header") { AgentHeader(agent) }
            if (cloud) item("cloud-machine") { PrivateCloudRows(model, listOf(agent), controls = !changing) }
            item("main") {
                val rows = if (agent.archived || !assigned) 1 else 3
                Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp)) {
                    if (mainChat != null) {
                        CloudRow(0, rows, "Open main chat", leading = { IconTile(ZIcons.Chat) }, onClick = { onOpenChat(mainChat) })
                    } else {
                        CloudRow(0, rows, "Its home device hasn't created the main chat yet.", leading = { IconTile(ZIcons.Chat) })
                    }
                    if (!agent.archived && assigned) {
                        if (line is AgentLine.Blocked) {
                            CloudRow(1, rows, "Call", line.why, leading = { IconTile(R.drawable.zi_microphone) })
                        } else {
                            val here = onLine.live && onLine.agentId == agent.id
                            CloudRow(
                                1, rows,
                                if (here) "On a call" else "Call",
                                when {
                                    here -> "Open the call"
                                    onLine.live -> "Ends your call with ${onLine.name}"
                                    else -> null
                                },
                                leading = { IconTile(R.drawable.zi_microphone) },
                                onClick = {
                                    when (line) {
                                        is AgentLine.Host -> if (voice.start(line.device, agent.id)) voice.requestStage()
                                        is AgentLine.Choose -> choosing = line.hosts
                                        is AgentLine.Blocked -> Unit
                                    }
                                },
                            )
                        }
                        CloudRow(2, rows, "New task", leading = { IconTile(ZIcons.Plus) }, onClick = { asking = Asking.Task })
                    }
                }
            }
            item("message") {
                Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp)) {
                    Row(verticalAlignment = Alignment.Bottom) {
                        OutlinedTextField(
                            value = text,
                            onValueChange = {
                                text = it
                                problem = null
                            },
                            enabled = canWrite,
                            placeholder = { Text("Message ${agent.name}") },
                            maxLines = 6,
                            shape = RoundedCornerShape(24.dp),
                            modifier = Modifier.weight(1f),
                        )
                        Spacer(Modifier.width(8.dp))
                        Button(onClick = ::send, enabled = canWrite && text.isNotBlank(), modifier = Modifier.heightIn(min = 56.dp)) { Text("Send") }
                    }
                    problem?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.padding(start = 12.dp, top = 6.dp),
                        )
                    }
                }
            }
            item("tasks") {
                Text(BOARD_TITLE, style = MaterialTheme.typography.titleLargeEmphasized, modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 28.dp))
            }
            if (agent.tasks.isEmpty()) {
                item("no-tasks") {
                    Text(
                        "No tasks yet",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 8.dp),
                    )
                }
            } else {
                for ((lane, title) in TASK_LANES) {
                    val tasks = boardLane(agent.tasks, lane)
                    if (tasks.isEmpty()) continue
                    cloudSection(title, key = "lane-${lane.name}") {
                        tasks.forEachIndexed { i, task ->
                            CloudRow(
                                i, tasks.size, task.title,
                                task.needs ?: task.assignedByAgentName?.let { "From $it" },
                                trailing = {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Text(
                                            relativeTimeLabel(task.lastActivityMs, now),
                                            style = MaterialTheme.typography.labelLarge,
                                            color = MaterialTheme.colorScheme.outline,
                                        )
                                        Box {
                                            IconButton(onClick = { moving = task.chatId }) {
                                                ZIcon(ZIcons.More, "Move to", Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                                            }
                                            ChoiceMenu(
                                                moving == task.chatId,
                                                onDismiss = { moving = null },
                                                listOf(
                                                    MenuSection(
                                                        "Move to",
                                                        TASK_LANES.map { (to, label) ->
                                                            MenuChoice(label, selected = to == task.lane, enabled = to != task.lane) { move(task.chatId, to) }
                                                        },
                                                    ),
                                                ),
                                            )
                                        }
                                    }
                                },
                                onClick = { onOpenChat(task.chatId) },
                            )
                        }
                    }
                }
            }
        }
        StatusBarScrim(list)
    }
    choosing?.let { hosts ->
        VoiceHostPicker(
            voice,
            onDismiss = { choosing = null },
            onStarted = { voice.requestStage() },
            onOpenSettings = onOpenVoiceSettings,
            agent = agent,
            among = hosts,
        )
    }
    when (asking) {
        Asking.Archive -> AlertDialog(
            onDismissRequest = { asking = null },
            icon = { ZIcon(ZIcons.Archive, null) },
            title = { Text(archiveTitle(agent)) },
            text = { Text(archiveBody(agent)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    setArchived(true)
                }) { Text("Archive") }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
        Asking.Delete -> AlertDialog(
            onDismissRequest = { asking = null },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text(deleteTitle(agent)) },
            text = { Text(deleteBody(agent)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    delete()
                }) { Text("Delete agent", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
        Asking.Continue -> AlertDialog(
            onDismissRequest = { asking = null },
            icon = { ZIcon(ZIcons.Refresh, null) },
            title = { Text(continueTitle(agent)) },
            text = { Text(continueBody(agent)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    continueMainChat()
                }) { Text(CONTINUE_ACTION) }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
        Asking.Task -> AgentTextDialog(
            title = "New task for ${agent.name}",
            body = "The task opens as a chat of its own. Write what you want done there.",
            placeholder = "A short title",
            confirm = "Create task",
            icon = ZIcons.Plus,
            blankAllowed = true,
            onDismiss = { asking = null },
            onConfirm = ::createTask,
        )
        null -> Unit
    }
    refused?.let { words ->
        AlertDialog(
            onDismissRequest = { refused = null },
            icon = { ZIcon(ZIcons.Warning, null) },
            title = { Text("Couldn't start a new main chat") },
            text = { Text(words) },
            confirmButton = { TextButton(onClick = { refused = null }) { Text("OK") } },
        )
    }
}

/** What the agent page is asking the person. */
private enum class Asking { Archive, Delete, Task, Continue }

/**
 * A dialog that asks for one line of text: a task's title, a group's name.
 * [blankAllowed] lets it be given empty, for a text that is optional.
 */
@Composable
internal fun AgentTextDialog(
    title: String,
    confirm: String,
    icon: Int,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
    body: String? = null,
    label: String? = null,
    placeholder: String? = null,
    current: String = "",
    blankAllowed: Boolean = false,
) {
    var text by rememberSaveable { mutableStateOf(current) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { ZIcon(icon, null) },
        title = { Text(title) },
        text = {
            Column {
                body?.let {
                    Text(it, style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(16.dp))
                }
                OutlinedTextField(
                    text, { text = it },
                    singleLine = true,
                    label = label?.let { { Text(it) } },
                    placeholder = placeholder?.let { { Text(it) } },
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    onConfirm(text.trim())
                },
                enabled = blankAllowed || text.isNotBlank(),
            ) { Text(confirm) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun AgentHeader(agent: AgentView) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().padding(start = 24.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AgentAvatar(agent, 72.dp)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            AgentName(agent, MaterialTheme.typography.headlineSmallEmphasized)
            agent.role?.let { Text(it, style = MaterialTheme.typography.bodyLarge, color = muted) }
            Spacer(Modifier.height(4.dp))
            AgentStatusLine(agent, MaterialTheme.typography.bodyMedium, muted)
            val extra = listOfNotNull(
                openTasksLabel(agent.openTasks),
                agent.asleepUntilMs?.let { "Asleep until ${resetLabel(it)}" },
                if (agent.archived) "Archived" else null,
            ).joinToString(" · ")
            if (extra.isNotEmpty()) Text(extra, style = MaterialTheme.typography.bodyMedium, color = muted)
        }
    }
}
