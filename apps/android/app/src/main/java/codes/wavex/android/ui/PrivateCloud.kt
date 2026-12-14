package codes.wavex.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.CloudAgentMachine
import uniffi.wavex_core.CloudCommand
import uniffi.wavex_core.ConnectivityState
import uniffi.wavex_core.CoreClient

/** Re-evaluate the core's personal-device and capability check on presence changes. */
@Composable
internal fun cloudHomeReady(model: AppModel, home: String?): Boolean {
    val tree by model.deviceTree.collectAsState()
    val client by model.client.collectAsState()
    val network by model.connectivity.collectAsState()
    return home != null && tree?.computers?.any { it.device.id == home && it.device.online } == true &&
        network?.state != ConnectivityState.OFFLINE && network?.state != ConnectivityState.RECONNECTING &&
        client?.cloudAgentHome(home) == true
}

internal fun AppModel.sameCloudAgent(client: CoreClient, agent: AgentView): Boolean {
    if (this.client.value !== client || !client.cloudAgentHome(agent.homeDeviceId)) return false
    val current = client.agent(agent.id) ?: return false
    return current.place == AgentPlace.CLOUD && current.homeDeviceId == agent.homeDeviceId &&
        current.runDeviceId == agent.runDeviceId && current.archived == agent.archived
}

@Composable
internal fun PrivateCloudRows(model: AppModel, agents: List<AgentView>, controls: Boolean) {
    val client by model.client.collectAsState()
    for ((home, group) in agents.filter { it.place == AgentPlace.CLOUD }.groupBy { it.homeDeviceId }) {
        val ready = cloudHomeReady(model, home)
        val owner = client
        key(owner, home, ready, group.map { Triple(it.id, it.runDeviceId, it.archived) }) {
            if (owner != null && ready) {
                MachineGroup(model, owner, home, group, controls)
            } else {
                for (agent in group) MachineDescription(agent, null, "Connect or update Wavex on the home computer.")
            }
        }
    }
}

@Composable
private fun MachineDescription(agent: AgentView, row: CloudAgentMachine?, problem: String?) {
    Column(Modifier.padding(horizontal = 24.dp, vertical = 8.dp)) {
        Text("${agent.name} · Cloud · Managed by ${agent.homeDeviceName ?: agent.homeDeviceId}", style = MaterialTheme.typography.titleMedium)
        val device = row?.deviceId?.ifEmpty { null } ?: agent.runDeviceId
        if (device.isNotEmpty()) Text(device, style = MaterialTheme.typography.bodySmall)
        Text(problem ?: row?.status ?: "Checking Cloud…", style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun MachineGroup(model: AppModel, client: CoreClient, home: String, agents: List<AgentView>, controls: Boolean) {
    var rows by remember { mutableStateOf(emptyList<CloudAgentMachine>()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var confirming by remember { mutableStateOf<CloudAgentMachine?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(busy, confirming) {
        if (busy || confirming != null) return@LaunchedEffect
        while (model.client.value === client) {
            try {
                val reply = client.cloudAgentMachines(home)
                if (agents.any { !model.sameCloudAgent(client, it) }) return@LaunchedEffect
                rows = reply
                problem = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                rows = emptyList()
                problem = agentsProblem(e)
            }
            delay(20_000)
        }
    }
    fun perform(row: CloudAgentMachine) {
        val command = row.command ?: return
        val agent = agents.singleOrNull { it.id == row.agentId } ?: return
        if (busy || row !in rows || !model.sameCloudAgent(client, agent)) return
        busy = true
        scope.launch {
            try {
                if (!model.sameCloudAgent(client, agent)) return@launch
                val reply = client.cloudAgentAction(home, agent.id, row.deviceId, command)
                if (model.sameCloudAgent(client, agent)) rows = listOf(reply)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (model.client.value === client) model.toast(agentsProblem(e))
            } finally {
                busy = false
            }
        }
    }
    for (agent in agents) {
        val row = rows.singleOrNull { it.agentId == agent.id }
        MachineDescription(agent, row, problem)
        if (controls) {
            Text(CLOUD_NOTE, modifier = Modifier.padding(horizontal = 24.dp), style = MaterialTheme.typography.bodySmall)
            val command = row?.command
            if (row != null && command != null) {
                TextButton(enabled = !busy, modifier = Modifier.padding(horizontal = 16.dp), onClick = {
                    if (cloudWarning(command) == null) perform(row) else confirming = row
                }) {
                    Text(when (command) {
                        CloudCommand.SLEEP -> "Sleep"
                        CloudCommand.WAKE -> "Wake"
                        else -> "Retry"
                    })
                }
            }
        }
    }
    confirming?.let { row ->
        val command = row.command ?: return@let
        val fresh = command == CloudCommand.START_FRESH
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(if (fresh) "Start with an empty Cloud machine?" else "Set up this agent's Cloud machine?") },
            text = { Text(cloudWarning(command).orEmpty()) },
            confirmButton = {
                TextButton(onClick = { confirming = null; perform(row) }) {
                    Text(if (fresh) "Start fresh" else "Set up machine",
                        color = if (fresh) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)
                }
            },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text("Cancel") } },
        )
    }
}
