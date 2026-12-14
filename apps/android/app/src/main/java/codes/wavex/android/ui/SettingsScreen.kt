package codes.wavex.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ThemeMode
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import uniffi.wavex_core.DeviceKind
import uniffi.wavex_core.DeviceNode
import uniffi.wavex_core.DevicePlacement
import uniffi.wavex_core.DeviceTree
import uniffi.wavex_core.coreVersion
import uniffi.wavex_core.relativeTimeLabel
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SettingsScreen(
    model: AppModel,
    onArchived: () -> Unit,
    onOpenVoiceSettings: () -> Unit = {},
    onBack: (() -> Unit)? = null,
    onOpenProviders: () -> Unit = {},
    onOpenCloud: () -> Unit = {},
    onOpenBilling: () -> Unit = {},
    onOpenIntegrations: () -> Unit = {},
) {
    val appearance by model.appearance.collectAsState()
    val groupByProject by model.groupByProject.collectAsState()
    var confirmSignOut by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val workspace by model.workspace.collectAsState()
    val owner by model.client.collectAsState()
    val deviceTree by model.deviceTree.collectAsState()
    val agents by model.agents.collectAsState()
    val privateAgents = agents?.agents.orEmpty().filter { it.place == uniffi.wavex_core.AgentPlace.CLOUD }
    val devices = remember(deviceTree, privateAgents) {
        val assigned = privateAgents.map { it.runDeviceId }.toSet()
        deviceTree?.let(::deviceRows).orEmpty().filterNot { it.first.kind == DeviceKind.CLOUD && it.first.id in assigned }
    }
    val agentNames = remember(agents) { agents?.agents.orEmpty().filterNot { it.place == uniffi.wavex_core.AgentPlace.CLOUD }.associate { it.id to it.name } }
    val list = androidx.compose.foundation.lazy.rememberLazyListState()
    Box(Modifier.fillMaxSize()) {
    LazyColumn(
        Modifier.fillMaxSize(),
        state = list,
        contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp, bottom = 48.dp),
    ) {
        if (onBack != null) {
            item {
                Box(Modifier.padding(start = 12.dp, top = 4.dp)) {
                    TonalCircleButton(codes.wavex.android.design.ZIcons.Back, "Back", onClick = onBack, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                }
            }
        }
        item { ScreenHeader("Settings", null) }
        item {
            Surface(
                shape = RoundedCornerShape(32.dp),
                color = MaterialTheme.colorScheme.primaryContainer,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Row(Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier.size(64.dp).clip(MaterialShapes.Cookie9Sided.toShape()).background(MaterialTheme.colorScheme.primary),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(model.accountName.take(1).uppercase(), style = MaterialTheme.typography.headlineSmallEmphasized, color = MaterialTheme.colorScheme.onPrimary)
                    }
                    Spacer(Modifier.width(16.dp))
                    Column {
                        Text(model.accountName, style = MaterialTheme.typography.titleLargeEmphasized, color = MaterialTheme.colorScheme.onPrimaryContainer)
                        Text(model.accountDetail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f))
                    }
                }
            }
        }
        section("Agents")
        item {
            val cloud = model.cloud
            LaunchedEffect(Unit) { cloud.refresh() }
            val offered = model.cloudOffered
            val count = if (offered) 4 else 2
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                CloudRow(0, count, "Providers", "Agents and their accounts on each device", leading = { IconTile(ZIcons.Bot) }, onClick = onOpenProviders)
                if (offered) {
                    CloudRow(1, count, "Cloud", cloud.problem?.title ?: cloud.githubAccount?.let { "GitHub @$it" } ?: "Connect GitHub", leading = { IconTile(ZIcons.Cloud) }, onClick = onOpenCloud)
                    val credits = cloud.credits?.let { "${codes.wavex.android.core.CloudStore.credits(it)} credits" }
                    val plan = cloud.billing?.plan?.let { "${it.name} plan" }
                    CloudRow(2, count, "Billing", listOfNotNull(plan, credits).joinToString(" · ").ifEmpty { "Plans and credits" }, leading = { IconTile(ZIcons.Wallet) }, onClick = onOpenBilling)
                }
                val apps = remember(workspace) { model.integrations()?.takeIf { it.known && it.available }?.apps }
                CloudRow(count - 1, count, "Integrations", IntegrationText.summary(apps), leading = { IconTile(ZIcons.Link) }, onClick = onOpenIntegrations)
            }
        }
        section("Appearance")
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                Surface(shape = segmentedShapes(0, 2).shape, color = cardColor()) {
                    Column(Modifier.padding(16.dp)) {
                        Text("Theme", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(12.dp))
                        Row(horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                            val modes = listOf(
                                Triple(ThemeMode.System, "System", ZIcons.Monitor),
                                Triple(ThemeMode.Light, "Light", ZIcons.Sun),
                                Triple(ThemeMode.Dark, "Dark", ZIcons.Moon),
                            )
                            modes.forEachIndexed { index, (mode, label, icon) ->
                                ToggleButton(
                                    checked = appearance.mode == mode,
                                    onCheckedChange = { model.setAppearance(appearance.copy(mode = mode)) },
                                    modifier = Modifier.weight(1f).semantics { role = Role.RadioButton },
                                    shapes = when (index) {
                                        0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                                        modes.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                                        else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                                    },
                                ) {
                                    ZIcon(icon, null, Modifier.size(ToggleButtonDefaults.IconSize))
                                    Spacer(Modifier.size(ToggleButtonDefaults.IconSpacing))
                                    Text(label)
                                }
                            }
                        }
                    }
                }
                SegmentedListItem(
                    onClick = { model.setAppearance(appearance.copy(dynamicColor = !appearance.dynamicColor)) },
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Magic) },
                    supportingContent = { Text("Tint Wavex with your wallpaper's palette") },
                    trailingContent = { Switch(appearance.dynamicColor, { model.setAppearance(appearance.copy(dynamicColor = it)) }) },
                ) { Text("Wallpaper colors") }
            }
        }
        section("Wallpaper")
        item { WallpaperSettings(model) }
        section("Sessions")
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                SegmentedListItem(
                    onClick = { model.setGroupByProject(!groupByProject) },
                    shapes = segmentedShapes(0, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Project) },
                    supportingContent = { Text("Recent sessions grouped by repository") },
                    trailingContent = { Switch(groupByProject, { model.setGroupByProject(it) }) },
                ) { Text("Group by project") }
                SegmentedListItem(
                    onClick = onArchived,
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Archive) },
                    supportingContent = { (workspace?.archived?.size ?: 0).takeIf { it > 0 }?.let { Text("$it sessions") } },
                    trailingContent = { ZIcon(ZIcons.ChevronRight, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.outline) },
                ) { Text("Archived sessions") }
            }
        }
        item {
            if (codes.wavex.android.voice.rememberVoiceVisible(model.voice)) {
                val style by model.voice.selectedStyle.collectAsState()
                Column {
                    Text(
                        "Voice",
                        style = MaterialTheme.typography.titleSmallEmphasized,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(start = 28.dp, top = 24.dp, bottom = 8.dp),
                    )
                    SegmentedListItem(
                        onClick = onOpenVoiceSettings,
                        shapes = segmentedShapes(0, 1),
                        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                        leadingContent = { IconTile(codes.wavex.android.R.drawable.zi_microphone) },
                        supportingContent = {
                            Text(style?.let { "Codex voice · ${codes.wavex.android.voice.VoiceController.styleLabel(it)}" } ?: "Codex voice device and style")
                        },
                        modifier = Modifier.padding(horizontal = 16.dp),
                    ) { Text("Voice") }
                }
            }
        }
        if (devices.isNotEmpty() || privateAgents.isNotEmpty()) {
            section("Devices")
            item {
                val now = remember(deviceTree) { System.currentTimeMillis() }
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                    devices.forEachIndexed { i, (device, nested) ->
                        androidx.compose.runtime.key(owner, deviceActionKey(device)) {
                            DeviceRow(model, device, nested, i, devices.size, device.agentIds.mapNotNull { agentNames[it] }, now)
                        }
                    }
                }
            }
            if (privateAgents.isNotEmpty()) item("private-cloud-machines") { PrivateCloudRows(model, privateAgents, controls = false) }
            item("add-server") {
                var adding by remember(owner) { mutableStateOf(false) }
                Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp)) {
                    CloudRow(0, 1, "Add a server", DeviceActionText.ADD_BODY, leading = { IconTile(ZIcons.Plus) }, onClick = { adding = true })
                }
                if (adding) AddServerFlow(model, onDone = { adding = false })
            }
            if (deviceTree?.allManual == true) {
                item {
                    Text(
                        "Every computer is set to “Only by hand”, so a new agent nobody places has nowhere to go.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 8.dp),
                    )
                }
            }
        }
        section("About")
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                SegmentedListItem(
                    onClick = {},
                    shapes = segmentedShapes(0, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Info) },
                    supportingContent = { Text("Wavex for Android · core ${coreVersion()}") },
                ) { Text("Version") }
                SegmentedListItem(
                    onClick = { if (model.isDemo) model.signOut() else confirmSignOut = true },
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Logout, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
                ) { Text(if (model.isDemo) "Leave demo" else "Sign out", color = MaterialTheme.colorScheme.error) }
            }
        }
    }
    StatusBarScrim(list)
    }
    if (confirmSignOut) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            icon = { ZIcon(ZIcons.Logout, null) },
            title = { Text("Sign out?") },
            text = { Text("Local drafts stay on this device.") },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    confirmSignOut = false
                    model.signOut()
                }) { Text("Sign out", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { confirmSignOut = false }) { Text("Cancel") } },
        )
    }
}

// A confirmation belongs to the machine and its keeper, even when the list reorders.
internal fun deviceActionKey(device: DeviceNode) = Triple(device.id, device.kind, device.parentDeviceId)

internal fun deviceRows(tree: DeviceTree): List<Pair<DeviceNode, Boolean>> = buildList {
    for (computer in tree.computers) {
        add(computer.device to false)
        computer.sandboxes.forEach { add(it to true) }
    }
    tree.cloud.forEach { add(it to false) }
    tree.phones.forEach { add(it to false) }
    tree.straySandboxes.forEach { add(it to false) }
}

internal fun placementLabel(placement: DevicePlacement): String = when (placement) {
    DevicePlacement.PREFERRED -> "Preferred"
    DevicePlacement.NORMAL -> "Normal"
    DevicePlacement.RARE -> "Rarely"
    DevicePlacement.MANUAL -> "Only by hand"
}

private fun deviceStatusLine(device: DeviceNode, nowMs: Long): String = listOfNotNull(
    when (device.kind) {
        DeviceKind.SERVER -> "Server"
        DeviceKind.SANDBOX -> "Sandbox"
        DeviceKind.CLOUD -> "Cloud"
        DeviceKind.COMPUTER, DeviceKind.PHONE -> null
    },
    when {
        device.isSelf -> "This device"
        device.online -> "Online"
        else -> device.lastSeenMs?.let { seen ->
            val label = relativeTimeLabel(seen, nowMs)
            if (label == "now") "Last seen just now" else "Last seen $label ago"
        } ?: "Offline"
    },
    device.version?.let { "v$it" },
).joinToString(" · ")

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun DeviceRow(model: AppModel, device: DeviceNode, nested: Boolean, index: Int, count: Int, agentNames: List<String>, nowMs: Long) {
    var choosing by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    // A sandbox is started and stopped by the computer that keeps it; a
    // server of the person's can be sent away.
    val keeper = device.parentDeviceId.takeIf { device.kind == DeviceKind.SANDBOX }
    val server = device.kind == DeviceKind.SERVER && !device.isSelf
    Box {
        SegmentedListItem(
            onClick = { if (device.canPlace || keeper != null || server) choosing = true },
            shapes = segmentedShapes(index, count),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (nested) Spacer(Modifier.width(24.dp))
                    IconTile(
                        when (device.kind) {
                            DeviceKind.COMPUTER -> ZIcons.Laptop
                            DeviceKind.SERVER -> ZIcons.Server
                            DeviceKind.SANDBOX -> ZIcons.Companions
                            DeviceKind.CLOUD -> ZIcons.Cloud
                            DeviceKind.PHONE -> ZIcons.Phone
                        },
                    )
                }
            },
            supportingContent = {
                Column {
                    Text(deviceStatusLine(device, nowMs))
                    if (agentNames.isNotEmpty()) Text("Agents: ${agentNames.joinToString(", ")}")
                    if (device.canPlace) Text("New agents: ${placementLabel(device.placement)}")
                }
            },
            trailingContent = {
                Box(
                    Modifier.size(10.dp).clip(CircleShape).background(
                        if (device.online || device.isSelf) successColor() else MaterialTheme.colorScheme.outlineVariant,
                    ),
                )
            },
        ) { Text(device.name) }
        if (keeper != null) {
            val keeperName = model.deviceTree.value?.computers?.firstOrNull { it.device.id == keeper }?.device?.name ?: keeper
            SandboxMenu(model, keeper, keeperName, device.id, choosing, onDismiss = { choosing = false })
        } else if (device.canPlace || server) {
            ChoiceMenu(
                choosing,
                { choosing = false },
                listOfNotNull(
                    MenuSection(
                        "New agents on ${device.name}",
                        DevicePlacement.entries.map { placement ->
                            MenuChoice(placementLabel(placement), placement == device.placement) {
                                if (placement != device.placement && !model.setDevicePlacement(device.id, placement)) {
                                    model.toast("Couldn't change where new agents go.")
                                }
                            }
                        },
                    ).takeIf { device.canPlace },
                    MenuSection(null, listOf(MenuChoice("Remove ${device.name}") { removing = true })).takeIf { server },
                ),
            )
        }
    }
    if (removing && server) {
        RemoveServerDialog(model, device.id, device.name, onDone = { removing = false })
    }
}

private fun LazyListScope.section(title: String) {
    item {
        Text(
            title,
            style = MaterialTheme.typography.titleSmallEmphasized,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(start = 28.dp, top = 24.dp, bottom = 8.dp),
        )
    }
}

@Composable
fun IconTile(
    icon: Int,
    container: Color = MaterialTheme.colorScheme.secondaryContainer,
    content: Color = MaterialTheme.colorScheme.onSecondaryContainer,
) {
    Box(Modifier.size(40.dp).clip(RoundedCornerShape(14.dp)).background(container), contentAlignment = Alignment.Center) {
        ZIcon(icon, null, Modifier.size(22.dp), tint = content)
    }
}

@Composable
private fun WallpaperSettings(model: AppModel) {
    val store = model.wallpaper
    val state by store.state.collectAsState()
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val picker = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia(),
    ) { uri -> if (uri != null) scope.launch { store.set(uri, "Photo") } }
    var effects by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val rows = if (state.set) 3 else 1
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
        SegmentedListItem(
            onClick = {
                picker.launch(androidx.activity.result.PickVisualMediaRequest(androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            shapes = segmentedShapes(0, rows),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = { IconTile(ZIcons.Image) },
            supportingContent = { Text(if (state.set) state.name ?: "Photo" else "Shown behind new sessions and the sessions list") },
        ) { Text(if (state.set) "Change wallpaper" else "Choose wallpaper") }
        if (state.set) {
            Box {
                SegmentedListItem(
                    onClick = { effects = true },
                    shapes = segmentedShapes(1, rows),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Magic) },
                    supportingContent = { Text("${codes.wavex.android.core.WallpaperStore.label(state.effect)} — ${codes.wavex.android.core.WallpaperStore.detail(state.effect)}") },
                ) { Text("Effect") }
                ChoiceMenu(effects, { effects = false }, listOf(MenuSection("Effect", codes.wavex.android.core.WallpaperStore.effects.map { e ->
                    MenuChoice(codes.wavex.android.core.WallpaperStore.label(e), e == state.effect) { store.setEffect(e) }
                })))
            }
            SegmentedListItem(
                onClick = { store.remove() },
                shapes = segmentedShapes(2, rows),
                colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                leadingContent = { IconTile(ZIcons.Delete, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
            ) { Text("Remove wallpaper", color = MaterialTheme.colorScheme.error) }
        }
    }
}
