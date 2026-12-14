package codes.wavex.android.ui

import android.util.Log
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import uniffi.wavex_core.AgentGroupDraft
import uniffi.wavex_core.AgentGroupView

/** What the groups page is asking the person, about which group. */
private sealed interface GroupAsk {
    object Add : GroupAsk
    class Rename(val group: AgentGroupView) : GroupAsk
    class Delete(val group: AgentGroupView) : GroupAsk
}

/**
 * The person's groups of agents: made, renamed, coloured and deleted here.
 * Which agents are in one is said in each agent's editor.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentGroupsScreen(model: AppModel, onBack: () -> Unit) {
    val agents by model.agents.collectAsState()
    val groups = agents?.groups.orEmpty()
    // The agents in use in a group: the archived ones aren't counted.
    val live = agents?.agents.orEmpty().map { it.id }.toSet()
    fun members(group: AgentGroupView) = group.agentIds.count { it in live }
    var asking by remember { mutableStateOf<GroupAsk?>(null) }

    fun failed(e: Exception) {
        Log.w("Wavex", "group change failed", e)
        model.toast("Couldn't change the group: ${agentsProblem(e)}")
    }

    /** Writes the group with a new name or a new colour; what isn't changed stays as it is. */
    fun save(group: AgentGroupView, name: String = group.name, hue: String? = group.hue) {
        try {
            model.saveAgentGroup(group.id, AgentGroupDraft(name, hue, group.leadAgentId))
        } catch (e: Exception) {
            failed(e)
        }
    }

    CloudPage("Groups", null, onBack) {
        item("groups") {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                if (groups.isEmpty()) {
                    CloudRow(0, 1, "No groups yet. Add one here, then put agents in it from their editor.")
                } else {
                    groups.forEachIndexed { i, group ->
                        GroupRow(
                            group, i, groups.size, groupMembers(members(group)),
                            onRename = { asking = GroupAsk.Rename(group) },
                            onColor = { hue -> save(group, hue = hue) },
                            onDelete = { asking = GroupAsk.Delete(group) },
                        )
                    }
                }
            }
        }
        item("add") {
            Box(Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp)) {
                CloudRow(
                    0, 1, "Add group",
                    leading = { IconTile(ZIcons.Plus) },
                    titleColor = MaterialTheme.colorScheme.primary,
                    onClick = { asking = GroupAsk.Add },
                )
            }
        }
    }

    when (val ask = asking) {
        GroupAsk.Add -> AgentTextDialog(
            title = "New group",
            confirm = "Add",
            icon = ZIcons.Plus,
            label = "Name",
            onDismiss = { asking = null },
            onConfirm = { name ->
                try {
                    model.saveAgentGroup(null, AgentGroupDraft(name, null, null))
                } catch (e: Exception) {
                    failed(e)
                }
            },
        )
        is GroupAsk.Rename -> AgentTextDialog(
            title = "Rename group",
            confirm = "Rename",
            icon = ZIcons.Rename,
            label = "Name",
            current = ask.group.name,
            onDismiss = { asking = null },
            onConfirm = { name -> save(ask.group, name = name) },
        )
        is GroupAsk.Delete -> AlertDialog(
            onDismissRequest = { asking = null },
            icon = { ZIcon(ZIcons.Delete, null) },
            text = { Text(deleteGroupBody(ask.group.name, members(ask.group))) },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    try {
                        model.deleteAgentGroup(ask.group.id)
                    } catch (e: Exception) {
                        failed(e)
                    }
                }) { Text("Delete group", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
        null -> Unit
    }
}

@Composable
private fun HueDot(hue: String?) {
    Box(
        Modifier.size(14.dp).background(
            if (hue == null) MaterialTheme.colorScheme.outlineVariant else agentHue(hue),
            CircleShape,
        ),
    )
}

@Composable
private fun GroupRow(
    group: AgentGroupView,
    index: Int,
    count: Int,
    detail: String,
    onRename: () -> Unit,
    onColor: (String?) -> Unit,
    onDelete: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    var colors by remember { mutableStateOf(false) }
    CloudRow(
        index, count, group.name, detail,
        leading = { Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) { HueDot(group.hue) } },
        trailing = {
            Box {
                IconButton(onClick = { menu = true }) {
                    ZIcon(ZIcons.More, "More", Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                ActionMenu(
                    menu,
                    onDismiss = { menu = false },
                    listOf(
                        MenuAction("Rename…", ZIcons.Rename, onClick = onRename),
                        MenuAction("Color", ZIcons.Magic) { colors = true },
                        MenuAction("Delete…", ZIcons.Delete, destructive = true, onClick = onDelete),
                    ),
                )
                ChoiceMenu(
                    colors,
                    onDismiss = { colors = false },
                    listOf(
                        MenuSection(
                            "Color",
                            listOf(MenuChoice("No color", group.hue == null, leading = { HueDot(null) }) { onColor(null) }) +
                                AGENT_HUE_NAMES.map { hue ->
                                    MenuChoice(titled(hue), group.hue == hue, leading = { HueDot(hue) }) { onColor(hue) }
                                },
                        ),
                    ),
                )
            }
        },
        onClick = onRename,
    )
}
