package codes.wavex.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.core.CloudStore
import codes.wavex.android.design.GeistMono
import kotlinx.coroutines.launch
import uniffi.wavex_core.AgentChangeKind
import uniffi.wavex_core.AgentsException
import uniffi.wavex_core.McpRequestDetail
import uniffi.wavex_core.NeedsYouItem
import uniffi.wavex_core.RequestLine
import uniffi.wavex_core.RequestOutcome
import uniffi.wavex_core.RequestStatus
import kotlin.coroutines.cancellation.CancellationException

internal fun requestOutcomeLabel(outcome: RequestOutcome): String = when (outcome.status) {
    RequestStatus.APPROVED -> "Approved"
    RequestStatus.DECLINED -> "Declined"
    RequestStatus.FAILED -> outcome.error?.let { "Approved, but it couldn't be done: $it" } ?: "Approved, but it couldn't be done."
    RequestStatus.PENDING -> "Still waiting. Try again."
}

internal fun requestLineValue(line: RequestLine): String = line.before?.let { "$it → ${line.value}" } ?: line.value

internal fun requestMcpFacts(detail: McpRequestDetail, device: String) =
    McpRequestText.facts(detail, device) + listOfNotNull(detail.authKind?.let { "Authentication" to it })

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun RequestScreen(model: AppModel, itemId: String, onBack: () -> Unit, onOpenChat: (String) -> Unit) {
    val owner by model.client.collectAsState()
    androidx.compose.runtime.key(owner, itemId) { RequestCard(model, itemId, onBack, onOpenChat) }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RequestCard(model: AppModel, itemId: String, onBack: () -> Unit, onOpenChat: (String) -> Unit) {
    val needs by model.needsYou.collectAsState()
    val problems by model.requestProblems.collectAsState()
    val waiting = needs?.items?.firstOrNull { it.id == itemId }
    var last by remember(itemId) { mutableStateOf<NeedsYouItem?>(null) }
    LaunchedEffect(waiting) { if (waiting != null) last = waiting }
    DisposableEffect(model) {
        model.watchRequests()
        onDispose { model.unwatchRequests() }
    }
    val entry = waiting ?: last
    val request = entry?.request
    val deletes = request?.change == AgentChangeKind.DELETE
    val agents by model.agents.collectAsState()
    val client by model.client.collectAsState()
    val target = agents?.let { (it.agents + it.archived).singleOrNull { a -> a.id == request?.targetAgentId } }
    val mayApprove = when {
        request?.change == AgentChangeKind.ALLOW_INTEGRATION -> target?.place == uniffi.wavex_core.AgentPlace.HOST
        !deletes && request?.change != AgentChangeKind.ARCHIVE -> true
        target == null || !canApproveDeletion(target.place) -> false
        target.place != uniffi.wavex_core.AgentPlace.CLOUD -> true
        else -> request?.deviceId == target.homeDeviceId && cloudHomeReady(model, target.homeDeviceId)
    }
    val scope = rememberCoroutineScope()
    var sending by remember(itemId) { mutableStateOf<Boolean?>(null) }
    var result by remember(itemId) { mutableStateOf<String?>(null) }
    var failed by remember(itemId) { mutableStateOf(false) }
    var unsent by remember(itemId) { mutableStateOf(false) }
    // An answer that never left this phone says nothing about a request
    // someone answered elsewhere in the meantime: that one is just over.
    val answeredElsewhere = waiting == null && sending == null && (result == null || unsent)

    fun answer(approve: Boolean) {
        if (entry == null || request == null || sending != null) return
        if (approve && !mayApprove) return
        val owner = client ?: return
        sending = approve
        result = null
        unsent = false
        scope.launch {
            try {
                if (model.client.value !== owner) return@launch
                val outcome = model.answerRequest(entry.id, entry.kind, request, approve)
                if (model.client.value !== owner) return@launch
                failed = outcome.status == RequestStatus.FAILED || outcome.status == RequestStatus.PENDING
                result = requestOutcomeLabel(outcome)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (model.client.value !== owner) return@launch
                failed = true
                unsent = true
                // A device that can't take the answer from here says where it
                // can be given, in a sentence of its own.
                result = if (e is AgentsException) agentsProblem(e) else "Couldn't send your answer: ${CloudStore.message(e)}"
                model.refreshRequests(force = true)
            } finally {
                sending = null
            }
        }
    }

    CloudPage("Request", null, onBack) {
        if (entry == null || request == null) {
            item("gone") {
                Text(
                    "This request is no longer waiting.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
        } else {
            item("what") {
                Column(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 4.dp, bottom = 8.dp)) {
                    Text(needsTitle(entry), style = MaterialTheme.typography.headlineSmallEmphasized)
                    Spacer(Modifier.height(6.dp))
                    val facts = listOfNotNull(
                        entry.agentName?.let { "Asked by $it" },
                        request.deviceName?.let { "On $it" },
                        request.tool?.let { "Tool: $it" },
                    )
                    for (fact in facts) {
                        Text(fact, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    entry.note?.let {
                        Spacer(Modifier.height(10.dp))
                        Text(it, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
            val mcp = request.mcpDetail
            if (mcp != null) {
                // All of it, ungated by length: a local server is a program
                // its computer starts, so the person reads the whole command
                // before the answer below it.
                val device = request.deviceName ?: request.deviceId
                val facts = requestMcpFacts(mcp, device)
                item("mcp") {
                    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                        facts.forEachIndexed { i, (label, value) ->
                            SegmentedListItem(
                                onClick = {},
                                shapes = segmentedShapes(i, facts.size),
                                colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                                supportingContent = { SelectionContainer { Text(value) } },
                            ) { Text(label) }
                        }
                    }
                }
                mcp.commandLine?.let { command ->
                    item("command") {
                        Column(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 16.dp)) {
                            Text("Command", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Spacer(Modifier.height(6.dp))
                            SelectionContainer {
                                Text(command, style = MaterialTheme.typography.bodyMedium, fontFamily = GeistMono, softWrap = true)
                            }
                            if (McpRequestText.runsCommand(mcp)) {
                                Spacer(Modifier.height(10.dp))
                                Text(McpRequestText.runsNote(device), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            } else if (request.lines.isNotEmpty()) {
                item("lines") {
                    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                        request.lines.forEachIndexed { i, line ->
                            SegmentedListItem(
                                onClick = {},
                                shapes = segmentedShapes(i, request.lines.size),
                                colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                                supportingContent = { SelectionContainer { Text(requestLineValue(line)) } },
                            ) { Text(line.field) }
                        }
                    }
                }
            }
            val warning = when {
                target?.place == uniffi.wavex_core.AgentPlace.CLOUD -> when (request.change) {
                    AgentChangeKind.DELETE -> CLOUD_DELETE
                    AgentChangeKind.ARCHIVE -> CLOUD_ARCHIVE
                    AgentChangeKind.ALLOW_INTEGRATION -> CLOUD_NOTE
                    else -> null
                }
                deletes -> DELETE_REQUEST_NOTE
                else -> null
            }
            if (warning != null) {
                item("delete-note") {
                    Text(
                        warning,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 16.dp),
                    )
                }
            }
            // What this page heard, or why the last answer given elsewhere in
            // the app couldn't be given, while the request still waits.
            val remembered = problems[itemId]?.takeIf { waiting != null && sending == null && result == null }
            val shown = result?.takeUnless { answeredElsewhere } ?: remembered
            val bad = if (result != null) failed else true
            shown?.let { text ->
                item("result") {
                    Text(
                        text,
                        style = MaterialTheme.typography.bodyLarge,
                        color = if (bad) MaterialTheme.colorScheme.error else successColor(),
                        modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 16.dp),
                    )
                }
            }
            if (waiting != null) {
                item("answer") {
                    Row(
                        Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 20.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        // What can't be undone is not the answer a glance lands on.
                        if (deletes) {
                            PrimaryCapsule("Decline", onClick = { answer(false) }, modifier = Modifier.weight(1f), enabled = sending == null, busy = sending == false)
                            SecondaryCapsule("Approve", onClick = { answer(true) }, modifier = Modifier.weight(1f), enabled = mayApprove && sending == null, busy = sending == true)
                        } else {
                            SecondaryCapsule("Decline", onClick = { answer(false) }, modifier = Modifier.weight(1f), enabled = sending == null, busy = sending == false)
                            PrimaryCapsule("Approve", onClick = { answer(true) }, modifier = Modifier.weight(1f), enabled = mayApprove && sending == null, busy = sending == true)
                        }
                    }
                }
            } else if (answeredElsewhere) {
                item("answered") {
                    Text(
                        "This request is no longer waiting.",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 16.dp),
                    )
                }
            }
            entry.chatId?.let { chat ->
                item("chat") { PlainCapsule("Open chat", onClick = { onOpenChat(chat) }, modifier = Modifier.padding(top = 8.dp)) }
            }
        }
    }
}
