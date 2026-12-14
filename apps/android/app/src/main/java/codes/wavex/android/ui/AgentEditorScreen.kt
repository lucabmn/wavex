package codes.wavex.android.ui

import android.util.Log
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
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
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.HarnessInfo
import uniffi.wavex_core.IntegrationState
import uniffi.wavex_core.McpServerInfo
import uniffi.wavex_core.ModelInfo

/** Something the editor asks a computer for, as far as it has got. */
private sealed interface Load<out T> {
    object Idle : Load<Nothing>
    object Loading : Load<Nothing>
    class Loaded<T>(val value: T) : Load<T>
    class Failed(val why: String) : Load<Nothing>
}

/** What was listed, once it is. */
@Suppress("UNCHECKED_CAST")
private val <T> Load<T>.loaded: T? get() = (this as? Load.Loaded<T>)?.value

/** A list a computer gives, or none where asking it failed: what isn't listed is its default. */
private suspend fun <T> listing(ask: suspend () -> List<T>): List<T> = try {
    ask()
} catch (e: CancellationException) {
    throw e
} catch (e: Exception) {
    Log.w("Wavex", "listing for the agent editor failed", e)
    emptyList()
}

/**
 * Making an agent ([agentId] null), and changing one of the person's own:
 * its name, what it is for, its face, its group and its instructions; where
 * a new one runs; the model its chats start with. What is set seldom (what
 * it may do unasked, its voice, whether it is the chief, the apps and
 * servers it may use) is folded away, as on the desktop and on iOS.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentEditorScreen(model: AppModel, agentId: String?, onBack: () -> Unit, onSaved: (String) -> Unit, onOpenIntegrations: (() -> Unit)? = null) {
    val client by model.client.collectAsState()
    androidx.compose.runtime.key(client, agentId) {
        AgentEditor(model, agentId, onBack, onSaved, onOpenIntegrations)
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun AgentEditor(model: AppModel, agentId: String?, onBack: () -> Unit, onSaved: (String) -> Unit, onOpenIntegrations: (() -> Unit)?) {
    val making = agentId == null
    val agents by model.agents.collectAsState()
    val agent = agentId?.let { id -> agents?.let { view -> (view.agents + view.archived).firstOrNull { it.id == id } } }
    if (!making && agent == null) {
        CloudPage("Edit agent", null, onBack) {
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

    val owner = remember { model.client.value }
    val tree by model.deviceTree.collectAsState()
    val homes = remember(tree) { model.agentHomes() }
    val creationId = rememberSaveable { java.util.UUID.randomUUID().toString() }
    var attemptedHome by rememberSaveable { mutableStateOf<String?>(null) }
    // A new one starts on the computer new agents go to; the person may pick
    // another, or let Wavex pick when it is made.
    var form by remember(agentId) {
        mutableStateOf(agent?.let(AgentForm::of) ?: attemptedHome?.let { AgentForm(homeDeviceId = it, place = AgentPlace.CLOUD) }
            ?: AgentForm(homeDeviceId = homes.firstOrNull { it.isDefault && it.runsAgents }?.deviceId))
    }
    var harnesses by remember(agentId) { mutableStateOf<Load<List<HarnessInfo>>>(Load.Idle) }
    var models by remember(agentId) { mutableStateOf<Load<List<ModelInfo>>>(Load.Idle) }
    var servers by remember(agentId) { mutableStateOf<Load<List<McpServerInfo>>>(Load.Idle) }
    var integrations by remember { mutableStateOf(model.integrations()) }
    var more by rememberSaveable(agentId) { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var unnamed by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val voice = model.voice
    val styles by remember(voice) { voice.snapshot.map { it.styles }.distinctUntilChanged() }.collectAsState(emptyList())

    // An agent whose group is gone is in none.
    val groups = agents?.groups.orEmpty()
    val groupId = form.groupId?.takeIf { id -> groups.any { it.id == id } }

    fun homeName(id: String?): String =
        if (id == null) PICKED_COMPUTER else homes.firstOrNull { it.deviceId == id }?.name ?: model.deviceName(id)

    fun homeOnline(id: String): Boolean = homes.firstOrNull { it.deviceId == id }?.online ?: false

    val home = homes.firstOrNull { it.deviceId == form.homeDeviceId }
    // The device whose catalog and servers the editor shows: where it lives.
    val device = form.homeDeviceId
    val deviceOnline = device != null && homeOnline(device)
    val deviceName = homeName(device)
    val cloud = form.place == AgentPlace.CLOUD
    val ready = (making || cloud) && cloudHomeReady(model, device)
    var offer by remember(owner, device, ready) { mutableStateOf<uniffi.wavex_core.CloudAgentOffer?>(null) }
    var refusal by remember(owner, device, ready) { mutableStateOf<String?>(null) }
    var confirm by remember(owner, device, ready, cloud) { mutableStateOf(false) }
    var refresh by remember { mutableStateOf(0) }
    LaunchedEffect(owner, device, ready, refresh) {
        if (!ready || owner == null || device == null) return@LaunchedEffect
        offer = null
        refusal = null
        try {
            val reply = owner.cloudAgentOffer(device)
            if (owner === model.client.value && reply.home == form.homeDeviceId && owner.cloudAgentHome(device)) offer = reply
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (owner === model.client.value && device == form.homeDeviceId) refusal = agentsProblem(e)
        }
    }
    val available = offer?.takeIf { ready && it.home == device }
    val latestOffer by androidx.compose.runtime.rememberUpdatedState(available)
    val cloudNote = when {
        device == null -> "Choose a personal home computer."
        !deviceOnline -> "The home computer is offline. Reconnect it to manage the Cloud machine."
        !ready -> "Connect or update Wavex on the home computer."
        available == null -> refusal ?: "Checking Cloud…"
        else -> null
    }
    val picked = available?.models?.firstOrNull { it.harness == form.harness && it.id == form.model }
    val validCloud = form.canSaveCloud(available)

    LaunchedEffect(Unit) {
        model.refreshIntegrations()
        integrations = model.integrations()
    }
    // Back from Integrations: what is connected may have changed.
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    androidx.compose.runtime.DisposableEffect(lifecycle) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_RESUME) integrations = model.integrations()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    LaunchedEffect(device, deviceOnline, cloud) {
        models = Load.Idle
        if (device == null || !deviceOnline || cloud) {
            harnesses = Load.Idle
            return@LaunchedEffect
        }
        harnesses = Load.Loading
        harnesses = Load.Loaded(listing { model.harnesses(device) })
    }
    val harnessesListed = harnesses is Load.Loaded
    LaunchedEffect(device, form.harness, harnessesListed) {
        val harness = form.harness
        if (device == null || harness == null || !harnessesListed) {
            models = Load.Idle
            return@LaunchedEffect
        }
        models = Load.Loading
        models = Load.Loaded(listing { model.models(device, harness) })
    }
    LaunchedEffect(device, more, cloud) {
        if (!more || cloud) return@LaunchedEffect
        if (device == null) {
            servers = Load.Idle
            return@LaunchedEffect
        }
        if (servers is Load.Loaded) return@LaunchedEffect
        servers = Load.Loading
        servers = try {
            Load.Loaded(model.listMcpServers(device))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Load.Failed(agentsProblem(e))
        }
    }

    fun pickHome(id: String?) {
        if (id == form.homeDeviceId) return
        val picked = homes.firstOrNull { it.deviceId == id }
        // What one computer offers says nothing of another's.
        form = form.copy(
            homeDeviceId = id,
            place = if (form.place == AgentPlace.SANDBOX && picked?.runsSandboxes != true) AgentPlace.HOST else form.place,
            harness = null,
            model = null,
            reasoning = null,
            access = null,
            servers = if (form.allServers) form.servers else emptyList(),
        )
        servers = Load.Idle
    }

    fun pickHarness(id: String?) {
        if (id == form.harness) return
        form = form.copy(harness = id, model = null, reasoning = null, access = if (id == null) null else form.access)
    }

    fun save(confirmed: Boolean = false) {
        if (busy) return
        if (form.trimmedName.isEmpty()) {
            unnamed = true
            scope.launch { list.animateScrollToItem(0) }
            return
        }
        if (owner !== model.client.value || form.place == AgentPlace.CLOUD && !cloud) return
        if (cloud && (owner == null || device == null || device != form.homeDeviceId ||
                !form.canSaveCloud(available) || latestOffer !== available || !owner.cloudAgentHome(device))) return
        if (cloud && making && !confirmed) {
            confirm = true
            return
        }
        busy = true
        problem = null
        val view = integrations
        val appsListed = if (view != null && view.known && view.available) view.apps.map { it.id } else null
        val serversListed = servers.loaded?.map { it.id }
        val draft = form.copy(groupId = groupId).draft(making, appsListed, serversListed)
        if (cloud && device != null && owner != null && available != null) {
            attemptedHome = device
            scope.launch {
                try {
                    if (owner !== model.client.value || latestOffer !== available || !owner.cloudAgentHome(device)) return@launch
                    val id = owner.saveCloudAgent(agentId ?: creationId, draft, making, if (making) available.cost else null)
                    if (owner === model.client.value && latestOffer === available && form.homeDeviceId == device && owner.cloudAgentHome(device)) onSaved(id)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (owner !== model.client.value || latestOffer !== available) return@launch
                    problem = "Couldn't confirm the save. ${agentsProblem(e)}"
                    refresh++
                    list.animateScrollToItem(0)
                } finally {
                    busy = false
                }
            }
            return
        }
        try {
            val id = model.saveAgent(agentId, draft)
            busy = false
            onSaved(id)
        } catch (e: Exception) {
            Log.w("Wavex", "save agent failed", e)
            busy = false
            // Said at the top of the form, with everything as the person left it.
            problem = "Couldn't save the agent: ${agentsProblem(e)}"
            scope.launch { list.animateScrollToItem(0) }
        }
    }

    // Why the model can't be picked here, when it can't.
    val catalogNote: String? = if (device == null) {
        "Pick the computer it runs on to choose a model. Until then new chats use that computer's default."
    } else {
        when (val h = harnesses) {
            Load.Idle -> if (deviceOnline) null else "$deviceName is offline, so its models can't be listed. New chats use its default."
            Load.Loading -> "Asking $deviceName for its models…"
            is Load.Failed -> h.why
            is Load.Loaded -> if (h.value.isEmpty()) "$deviceName didn't list any models. New chats use its default." else null
        }
    }
    val listedHarnesses = harnesses.loaded.orEmpty()
    val listedModels = models.loaded.orEmpty()
    val canPick = listedHarnesses.isNotEmpty()
    val levels = listedModels.firstOrNull { it.id == form.model }?.reasoningLevels
        ?: listedHarnesses.firstOrNull { it.id == form.harness }?.reasoningLevels.orEmpty()

    if (confirm && available != null) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Create a Cloud agent?") },
            text = { Text("$CLOUD_CREATE\n\n${available.cost}\n\n$CLOUD_NOTE") },
            confirmButton = { TextButton(onClick = { confirm = false; save(true) }) { Text("Create agent") } },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
        )
    }
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(
                top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp,
                bottom = maxOf(
                    WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding(),
                    WindowInsets.ime.asPaddingValues().calculateBottomPadding(),
                ) + 32.dp,
            ),
            modifier = Modifier.fillMaxSize(),
        ) {
            item("back") {
                Box(Modifier.padding(start = 12.dp, top = 4.dp)) {
                    TonalCircleButton(ZIcons.Close, "Cancel", onClick = onBack, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                }
            }
            item("header") {
                ScreenHeader(if (making) "New agent" else "Edit agent", null) {
                    TextButton(onClick = { save() }, enabled = !busy && (!cloud || validCloud)) {
                        Text(if (making) "Create" else "Save", style = MaterialTheme.typography.titleMedium)
                    }
                }
            }
            problem?.let { text ->
                item("problem") {
                    Text(
                        text,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.padding(horizontal = 28.dp, vertical = 4.dp),
                    )
                }
            }

            item("identity") {
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedTextField(
                        value = form.name,
                        onValueChange = {
                            form = form.copy(name = it)
                            if (unnamed && it.isNotBlank()) unnamed = false
                        },
                        label = { Text("Name") },
                        placeholder = { Text("Ada") },
                        singleLine = true,
                        isError = unnamed,
                        supportingText = if (unnamed) {
                            { Text("Give it a name.") }
                        } else {
                            null
                        },
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words),
                        shape = RoundedCornerShape(16.dp),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = form.role,
                        onValueChange = { form = form.copy(role = it) },
                        label = { Text("Role") },
                        placeholder = { Text("Research, inbox, releases…") },
                        singleLine = true,
                        shape = RoundedCornerShape(16.dp),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = form.emoji,
                        // One emoji: the one typed last.
                        onValueChange = { form = form.copy(emoji = lastGrapheme(it)) },
                        label = { Text("Emoji") },
                        placeholder = { Text("One emoji") },
                        singleLine = true,
                        shape = RoundedCornerShape(16.dp),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    PickerRow(
                        0, 1, "Group",
                        groups.firstOrNull { it.id == groupId }?.name ?: "No group",
                        sections = listOf(
                            MenuSection(
                                null,
                                listOf(MenuChoice("No group", groupId == null) { form = form.copy(groupId = null) }) +
                                    groups.map { g -> MenuChoice(g.name, g.id == groupId) { form = form.copy(groupId = g.id) } },
                            ),
                        ),
                    )
                }
            }

            item("instructions") {
                Column {
                    SectionTitle("Instructions")
                    Column(Modifier.padding(horizontal = 16.dp)) {
                        OutlinedTextField(
                            value = form.instructions,
                            onValueChange = { form = form.copy(instructions = it) },
                            placeholder = { Text("Who it is and how it should work.") },
                            minLines = 5,
                            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                            shape = RoundedCornerShape(16.dp),
                            modifier = Modifier.fillMaxWidth().heightIn(min = 140.dp),
                        )
                        Text(
                            instructionsCounter(form.instructions),
                            style = MaterialTheme.typography.labelMedium,
                            color = if (instructionUnits(form.instructions) > MAX_INSTRUCTIONS) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline,
                            textAlign = TextAlign.End,
                            modifier = Modifier.fillMaxWidth().padding(top = 4.dp, end = 4.dp),
                        )
                    }
                    Note("Longer knowledge belongs in files in its folder.")
                }
            }

            // Where it runs
            if (making) {
                val devices = listOf(MenuChoice(LET_WAVEX_PICK, form.homeDeviceId == null) { pickHome(null) }) +
                    homes.map { h ->
                        val state = listOfNotNull(if (h.online) "Online" else "Offline", if (h.isDefault) "Default" else null).joinToString(" · ")
                        MenuChoice(
                            h.name,
                            h.deviceId == form.homeDeviceId,
                            supporting = if (h.runsAgents) state else "Its Wavex doesn't run agents yet",
                            enabled = h.runsAgents,
                        ) { pickHome(h.deviceId) }
                    }
                val places = buildList {
                    add(MenuChoice(placeLabel(AgentPlace.HOST), form.place == AgentPlace.HOST) { form = form.copy(place = AgentPlace.HOST) })
                    if (home?.runsSandboxes == true) {
                        add(MenuChoice(placeLabel(AgentPlace.SANDBOX), form.place == AgentPlace.SANDBOX) { form = form.copy(place = AgentPlace.SANDBOX) })
                    }
                    add(MenuChoice(placeLabel(AgentPlace.CLOUD), cloud, supporting = cloudNote ?: CLOUD_CREATE, enabled = available != null) {
                        form = form.copy(place = AgentPlace.CLOUD)
                    })
                }
                editorSection("Runs on", "where", footer = placeNote(form.place, deviceName)) {
                    val movable = !busy && attemptedHome == null
                    PickerRow(0, 2, "Runs on", form.homeDeviceId?.let { homeName(it) } ?: LET_WAVEX_PICK, enabled = movable, sections = listOf(MenuSection(null, devices)))
                    PickerRow(1, 2, "Where it works", placeLabel(form.place), enabled = movable, sections = listOf(MenuSection(null, places)))
                }
            } else {
                editorSection("Runs on", "where", footer = WHERE_FIXED) {
                    CloudRow(0, 1, "Runs on", "$deviceName · ${placeLabel(form.place)}")
                }
            }

            // The model its new chats start with
            if (refusal != null) item("check-cloud") {
                TextButton(onClick = { refresh++ }) { Text("Check Cloud again") }
            }
            if (cloud) {
                val choices = listOf(MenuChoice("Cloud default", form.harness == null) { pickHarness(null) }) +
                    available?.models.orEmpty().map { m ->
                        MenuChoice(m.label, picked == m, supporting = m.harness) {
                            form = form.copy(harness = m.harness, model = m.id, reasoning = null)
                        }
                    }
                editorSection("Cloud model", "cloud-model", footer = cloudNote ?: if (!validCloud) {
                    "Choose a model available in Cloud."
                } else listOfNotNull(if (making) CLOUD_CREATE else null, available?.cost, CLOUD_NOTE).joinToString(" ")) {
                    val levels = picked?.reasoningLevels.orEmpty()
                    PickerRow(0, 2, "Model", picked?.label ?: form.model ?: "Cloud default", enabled = available != null,
                        sections = listOf(MenuSection(null, choices)))
                    val reasoning = listOf(MenuChoice("Default", form.reasoning == null) { form = form.copy(reasoning = null) }) +
                        levels.map { level -> MenuChoice(titled(level), level == form.reasoning) { form = form.copy(reasoning = level) } }
                    PickerRow(1, 2, "Reasoning", form.reasoning?.let(::titled) ?: "Default", enabled = levels.isNotEmpty(),
                        sections = listOf(MenuSection(null, reasoning)))
                }
            } else {
                val harnessChoices = listOf(MenuChoice(DEVICE_DEFAULT, form.harness == null) { pickHarness(null) }) +
                    listedHarnesses.map { h -> MenuChoice(h.label, h.id == form.harness) { pickHarness(h.id) } }
                val harnessShown = form.harness?.let { id -> listedHarnesses.firstOrNull { it.id == id }?.label ?: id } ?: DEVICE_DEFAULT
                val modelChoices = listOf(MenuChoice(DEVICE_DEFAULT, form.model == null) { form = form.copy(model = null, reasoning = null) }) +
                    listedModels.map { m ->
                        MenuChoice(m.label, m.id == form.model, supporting = m.description) {
                            val keep = form.reasoning?.takeIf { it in m.reasoningLevels }
                            form = form.copy(model = m.id, reasoning = keep)
                        }
                    }
                val modelShown = form.model?.let { id -> listedModels.firstOrNull { it.id == id }?.label ?: id } ?: DEVICE_DEFAULT
                val reasoningChoices = listOf(MenuChoice(DEVICE_DEFAULT, form.reasoning == null) { form = form.copy(reasoning = null) }) +
                    levels.map { l -> MenuChoice(titled(l), l == form.reasoning) { form = form.copy(reasoning = l) } }
                editorSection(
                    "Model for new chats", "model",
                    footer = catalogNote ?: "Tasks handed to it from now on start with this. Chats it already has keep theirs.",
                ) {
                    PickerRow(0, 3, "Harness", harnessShown, enabled = canPick, sections = listOf(MenuSection(null, harnessChoices)))
                    PickerRow(1, 3, "Model", modelShown, enabled = canPick && form.harness != null, sections = listOf(MenuSection(null, modelChoices)))
                    PickerRow(
                        2, 3, "Reasoning", form.reasoning?.let(::titled) ?: DEVICE_DEFAULT,
                        enabled = canPick && form.harness != null && levels.isNotEmpty(),
                        sections = listOf(MenuSection(null, reasoningChoices)),
                    )
                }
            }
            item("more") {
                TextButton(onClick = { more = !more }, modifier = Modifier.padding(start = 16.dp, top = 12.dp)) {
                    Text(if (more) "Fewer options" else "More options", style = MaterialTheme.typography.titleSmall)
                }
            }

            if (more) {
                // What it may do unasked is kept with the harness, so there is
                // none to set until one is chosen.
                val accessChoices = listOf(MenuChoice(DEVICE_DEFAULT, form.access == null) { form = form.copy(access = null) }) +
                    // Only the levels the chosen harness honours, when its computer says.
                    offeredAccess(if (cloud) null else listedHarnesses.firstOrNull { it.id == form.harness })
                        .map { m -> MenuChoice(m.label, form.access == m.wire, supporting = m.hint) { form = form.copy(access = m.wire) } }
                editorSection(
                    "May do without asking", "access",
                    footer = if (form.harness == null) "Choose a model to set this." else "Applies to chats it starts from now on.",
                ) {
                    PickerRow(0, 1, "Access", accessLabel(form.access), enabled = form.harness != null, sections = listOf(MenuSection(null, accessChoices)))
                }

                // One it has that isn't offered here stays its own until another is picked.
                val voices = styles + listOfNotNull(form.voice?.takeIf { it !in styles })
                val voiceChoices = listOf(MenuChoice("Default", form.voice == null) { form = form.copy(voice = null) }) +
                    voices.map { s -> MenuChoice(titled(s), s == form.voice) { form = form.copy(voice = s) } }
                editorSection("Voice", "voice", footer = "The voice it speaks with on a call. Default is the one from Settings.") {
                    PickerRow(0, 1, "Voice", form.voice?.let(::titled) ?: "Default", sections = listOf(MenuSection(null, voiceChoices)))
                }

                editorSection("Chief", "chief") {
                    ToggleRow(
                        0, 1, "Chief",
                        "The chief can create agents and hand tasks to any of them. There is one: making this agent the chief unmakes the other.",
                        form.chief,
                    ) { form = form.copy(chief = it) }
                }

                if (!cloud) {
                    val appNotes = buildList {
                        add("It reads there on its own. Anything that changes something asks you first.")
                        if (form.place == AgentPlace.SANDBOX) {
                            add("Connected accounts don't work in a sandbox yet: an agent running there can't reach them. What you allow here applies once they do.")
                        }
                    }
                    val known = integrations?.known == true
                    val available = integrations?.available == true
                    val apps = integrations?.apps.orEmpty()
                    val appsError = integrations?.error
                    editorSection("Apps it may use", "apps", footer = appNotes.joinToString("\n\n")) {
                        when {
                            !known -> CloudRow(0, 1, "Loading apps…")
                            !available || apps.isEmpty() -> CloudRow(0, 1, appsError?.let(::sentence) ?: "There are no apps to connect here.")
                            else -> apps.forEachIndexed { i, app ->
                                val connected = app.state == IntegrationState.CONNECTED
                                ToggleRow(i, apps.size, app.name, if (connected) null else "Not connected", app.id in form.apps, enabled = connected) { on ->
                                    form = form.copy(apps = form.apps.filter { it != app.id } + listOfNotNull(app.id.takeIf { on }))
                                }
                            }
                        }
                    }
                    // An app that isn't connected is connected on the Integrations page.
                    if (onOpenIntegrations != null && known && available && apps.any { it.state != IntegrationState.CONNECTED }) {
                        item("connect-apps") {
                            TextButton(onClick = onOpenIntegrations, modifier = Modifier.padding(start = 16.dp)) {
                                Text("Connect apps", style = MaterialTheme.typography.titleSmall)
                            }
                        }
                    }

                    val listed = servers.loaded
                    val why: String? = when (val s = servers) {
                        Load.Idle -> if (device == null) "Pick the computer it runs on to name its servers." else null
                        Load.Loading -> "Asking $deviceName for its servers…"
                        is Load.Failed -> s.why
                        is Load.Loaded -> if (s.value.isEmpty()) "$deviceName has no MCP servers." else null
                    }
                    val named = if (form.allServers) emptyList() else listed.orEmpty()
                    val rows = 1 + named.size + if (why != null) 1 else 0
                    editorSection("MCP servers it may use", "servers") {
                        // Naming servers takes the list of them: without it the
                        // agent keeps what it has.
                        ToggleRow(
                            0, rows, "All enabled servers", "Turn this off to name the servers its chats may use.",
                            form.allServers, enabled = listed != null || !form.allServers,
                        ) { form = form.copy(allServers = it) }
                        named.forEachIndexed { i, server ->
                            ToggleRow(
                                i + 1, rows, server.name,
                                if (server.enabled) server.accountLabel else "Turned off on $deviceName.",
                                server.id in form.servers,
                            ) { on -> form = form.copy(servers = form.servers.filter { it != server.id } + listOfNotNull(server.id.takeIf { on })) }
                        }
                        why?.let { CloudRow(rows - 1, rows, it) }
                    }
                }
            }
        }
        StatusBarScrim(list)
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private fun LazyListScope.editorSection(title: String, key: String, footer: String? = null, content: @Composable () -> Unit) {
    item(key) {
        Column {
            SectionTitle(title)
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) { content() }
            footer?.let { Note(it) }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun SectionTitle(title: String) {
    Text(
        title,
        style = MaterialTheme.typography.titleSmallEmphasized,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 28.dp, top = 24.dp, bottom = 8.dp),
    )
}

@Composable
private fun Note(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 8.dp),
    )
}

/** A row that picks one of several: its title, and the choice, which opens the others. */
@Composable
internal fun PickerRow(
    index: Int,
    count: Int,
    title: String,
    value: String,
    enabled: Boolean = true,
    detail: String? = null,
    sections: List<MenuSection>,
) {
    var open by remember { mutableStateOf(false) }
    val tone = if (enabled) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.outline
    CloudRow(
        index, count, title, detail,
        trailing = {
            Box {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        value,
                        style = MaterialTheme.typography.bodyLarge,
                        color = tone,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 180.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    ZIcon(ZIcons.ChevronDown, null, Modifier.size(16.dp), tint = tone)
                }
                ChoiceMenu(open, onDismiss = { open = false }, sections)
            }
        },
        enabled = enabled,
        onClick = { open = true },
    )
}

/** A row with a switch; the whole row turns it. */
@Composable
internal fun ToggleRow(
    index: Int,
    count: Int,
    title: String,
    detail: String?,
    on: Boolean,
    enabled: Boolean = true,
    changed: (Boolean) -> Unit,
) {
    CloudRow(
        index, count, title, detail,
        trailing = { Switch(checked = on, onCheckedChange = null, enabled = enabled) },
        enabled = enabled,
        onClick = { changed(!on) },
    )
}
