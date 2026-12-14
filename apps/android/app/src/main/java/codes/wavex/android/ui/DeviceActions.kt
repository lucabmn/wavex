package codes.wavex.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.GeistMono
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import kotlinx.coroutines.launch
import uniffi.wavex_core.AddedServer
import uniffi.wavex_core.SandboxAction
import uniffi.wavex_core.SandboxRunState
import uniffi.wavex_core.SandboxView
import kotlin.coroutines.cancellation.CancellationException

/**
 * What the person does to their machines from the phone: starting, stopping
 * and making anew a sandbox, and adding or removing a server. The words are
 * the desktop's (`agents.machine`, `devices.servers` there).
 */
internal object DeviceActionText {
    fun label(action: SandboxAction): String = when (action) {
        SandboxAction.START -> "Start"
        SandboxAction.STOP -> "Stop"
        SandboxAction.RETRY -> "Try again"
    }

    fun state(state: SandboxRunState): String = when (state) {
        SandboxRunState.CREATING -> "Making its sandbox…"
        SandboxRunState.RUNNING -> "Its sandbox is running"
        SandboxRunState.STOPPED -> "Its sandbox is stopped"
        SandboxRunState.FAILED -> "Its sandbox couldn't be started"
    }

    /** What can be done to a sandbox as it stands. */
    fun actions(state: SandboxRunState): List<SandboxAction> = when (state) {
        SandboxRunState.CREATING -> emptyList()
        SandboxRunState.RUNNING -> listOf(SandboxAction.STOP)
        SandboxRunState.STOPPED -> listOf(SandboxAction.START)
        SandboxRunState.FAILED -> listOf(SandboxAction.RETRY)
    }

    const val ADD_BODY = "For a computer with no screen to sign in on. You get a code to enter there."
    const val CODE_BODY = "Run this on the server, with Wavex installed there."

    fun loginLine(code: String) = "wavex login --code $code"

    fun expires(expiresAtMs: Long, nowMs: Long): String {
        val minutes = maxOf(1L, (expiresAtMs - nowMs + 30_000) / 60_000)
        return "The code works once and runs out in $minutes ${if (minutes == 1L) "minute" else "minutes"}."
    }

    fun removeTitle(name: String) = "Remove “$name”?"

    fun removeBody(agents: List<String>): String {
        val head = "It is signed out and can't reach your account any more."
        val tail = "Its chats stay, so you can still read them, and nothing on the server itself is deleted."
        if (agents.isEmpty()) return "$head $tail"
        val names = when (agents.size) {
            1 -> agents[0]
            2 -> "${agents[0]} and ${agents[1]}"
            else -> agents.dropLast(1).joinToString(", ") + ", and " + agents.last()
        }
        val lives = if (agents.size == 1) {
            "$names lives on it and needs another computer before it can work again."
        } else {
            "$names live on it and need another computer before they can work again."
        }
        return "$head $lives $tail"
    }
}

private sealed interface SandboxLook {
    data object Asking : SandboxLook
    data class Known(val view: SandboxView) : SandboxLook
    data class Problem(val why: String) : SandboxLook
}

/**
 * A sandbox's actions, as the computer that keeps it says it stands when the
 * menu opens. Anchor it in the Box of the row or button that opens it.
 */
@Composable
internal fun SandboxMenu(model: AppModel, keeper: String, keeperName: String, sandbox: String, open: Boolean, onDismiss: () -> Unit) {
    val owner = model.client.collectAsState().value
    var look by remember(owner, keeper, sandbox) { mutableStateOf<SandboxLook>(SandboxLook.Asking) }
    var failure by remember(owner, keeper, sandbox) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(open, owner, keeper, sandbox) {
        if (!open) return@LaunchedEffect
        look = SandboxLook.Asking
        look = try {
            val client = model.client.value?.takeIf { it === owner } ?: throw uniffi.wavex_core.AgentsException.Internal("Not signed in")
            val listed = client.listSandboxes(keeper)
            listed.sandboxes.firstOrNull { it.deviceId == sandbox }?.let { SandboxLook.Known(it) }
                ?: SandboxLook.Problem(listed.unavailable?.let(::sentence) ?: "$keeperName doesn't keep this sandbox any more.")
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            SandboxLook.Problem(agentsProblem(e))
        }
    }
    val choices = when (val shown = look) {
        SandboxLook.Asking -> listOf(MenuChoice("Asking $keeperName…", enabled = false) {})
        is SandboxLook.Problem -> listOf(MenuChoice(shown.why, enabled = false) {})
        is SandboxLook.Known -> listOf(MenuChoice(DeviceActionText.state(shown.view.state), supporting = shown.view.error, enabled = false) {}) +
            DeviceActionText.actions(shown.view.state).map { action ->
                MenuChoice(DeviceActionText.label(action)) {
                    scope.launch {
                        try {
                            val client = model.client.value?.takeIf { it === owner } ?: return@launch
                            client.sandboxAction(keeper, sandbox, action)
                        } catch (e: CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            // An old or switched-off computer says so in a sentence of its own.
                            failure = agentsProblem(e)
                        }
                    }
                }
            }
    }
    ChoiceMenu(open, onDismiss, listOf(MenuSection("Sandbox on $keeperName", choices)))
    failure?.let { why ->
        AlertDialog(
            onDismissRequest = { failure = null },
            title = { Text("That didn't work") },
            text = { Text(why) },
            confirmButton = { TextButton(onClick = { failure = null }) { Text("OK") } },
        )
    }
}

/** Asks before sending a server away, naming the agents that live on it. */
@Composable
internal fun RemoveServerDialog(model: AppModel, deviceId: String, name: String, onDone: () -> Unit) {
    val owner = remember(deviceId) { model.client.value }
    var living by remember(deviceId) { mutableStateOf<List<String>?>(null) }
    var failure by remember(deviceId) { mutableStateOf<String?>(null) }
    var busy by remember(deviceId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(deviceId) {
        val names = model.agents.value?.agents.orEmpty().associate { it.id to it.name }
        val ids = try {
            owner?.listServers()?.firstOrNull { it.deviceId == deviceId }?.agentIds.orEmpty()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            emptyList()
        }
        living = ids.mapNotNull { names[it] }
    }
    AlertDialog(
        onDismissRequest = { if (!busy) onDone() },
        icon = { ZIcon(ZIcons.Delete, null) },
        title = { Text(DeviceActionText.removeTitle(name)) },
        text = {
            Column {
                Text(living?.let { DeviceActionText.removeBody(it) } ?: "Asking which agents live on it…")
                failure?.let {
                    Spacer(Modifier.height(12.dp))
                    Text("Couldn't remove the server. $it", color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    busy = true
                    failure = null
                    scope.launch {
                        try {
                            val client = model.client.value?.takeIf { it === owner } ?: return@launch
                            client.removeServer(deviceId)
                            onDone()
                        } catch (e: CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            failure = agentsProblem(e)
                        } finally {
                            busy = false
                        }
                    }
                },
                enabled = living != null && !busy,
            ) { Text("Remove server", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDone, enabled = !busy) { Text("Cancel") } },
    )
}

/** Asks for an optional name, adds the server, and shows the line to sign it in with. */
@Composable
internal fun AddServerFlow(model: AppModel, onDone: () -> Unit) {
    val owner = remember { model.client.value }
    var added by remember { mutableStateOf<AddedServer?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf(true) }
    var sending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    if (asking) {
        AgentTextDialog(
            title = "Add a server",
            confirm = "Get a code",
            icon = ZIcons.Server,
            onDismiss = { asking = false },
            onConfirm = { name ->
                sending = true
                scope.launch {
                    try {
                        val client = model.client.value?.takeIf { it === owner } ?: throw uniffi.wavex_core.AgentsException.Internal("Not signed in")
                        val reply = client.addServer(name.ifBlank { null })
                        if (model.client.value === client) added = reply
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        failure = agentsProblem(e)
                    } finally {
                        sending = false
                    }
                }
            },
            body = DeviceActionText.ADD_BODY,
            label = "Name",
            placeholder = "Optional",
            blankAllowed = true,
        )
    }
    added?.let { server ->
        val line = DeviceActionText.loginLine(server.code)
        AlertDialog(
            onDismissRequest = onDone,
            icon = { ZIcon(ZIcons.Server, null) },
            title = { Text("Sign in on the server") },
            text = {
                Column {
                    Text(DeviceActionText.CODE_BODY)
                    Spacer(Modifier.height(12.dp))
                    SelectionContainer { Text(line, fontFamily = GeistMono, style = MaterialTheme.typography.bodyLarge) }
                    Spacer(Modifier.height(12.dp))
                    Text(DeviceActionText.expires(server.expiresAtMs, System.currentTimeMillis()), style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = { TextButton(onClick = { clipboard.setText(AnnotatedString(line)) }) { Text("Copy the command") } },
            dismissButton = { TextButton(onClick = onDone) { Text("Done") } },
        )
    }
    failure?.let { why ->
        AlertDialog(
            onDismissRequest = onDone,
            title = { Text("Couldn't add the server") },
            text = { Text(why) },
            confirmButton = { TextButton(onClick = onDone) { Text("OK") } },
        )
    }
    // Cancelled before a code was asked for: nothing more to show.
    LaunchedEffect(asking, sending, added, failure) {
        if (!asking && !sending && added == null && failure == null) onDone()
    }
}
