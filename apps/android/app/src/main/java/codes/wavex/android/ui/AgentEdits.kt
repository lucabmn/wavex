package codes.wavex.android.ui

import codes.wavex.android.core.CloudStore
import uniffi.wavex_core.AgentDraft
import uniffi.wavex_core.AgentPlace
import uniffi.wavex_core.AgentTask
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.AgentsException
import uniffi.wavex_core.ChatConfig
import uniffi.wavex_core.HarnessInfo
import uniffi.wavex_core.McpChangeKind
import uniffi.wavex_core.NeedsYouItem
import uniffi.wavex_core.RequestView
import uniffi.wavex_core.SandboxLevel
import uniffi.wavex_core.TaskLane
import java.text.BreakIterator
import java.text.NumberFormat
import java.util.Locale

// What the agent editor holds while the person changes it, and the words and
// rules the pages that change agents share. Nothing here talks to the core:
// the pages hand it what they read and save what it makes. The same words
// and rules are the iOS app's (`AgentEdits.swift`).

data class AgentForm(
    val name: String = "",
    val role: String = "",
    val emoji: String = "",
    val groupId: String? = null,
    val instructions: String = "",
    /** Where a new agent lives; null lets the person's computers pick. */
    val homeDeviceId: String? = null,
    val place: AgentPlace = AgentPlace.HOST,
    /** What its new chats start with; no harness is its computer's default. */
    val harness: String? = null,
    val model: String? = null,
    val reasoning: String? = null,
    val access: String? = null,
    val voice: String? = null,
    val chief: Boolean = false,
    /** The connected apps it may use, by id. */
    val apps: List<String> = emptyList(),
    /** Every enabled MCP server, or only [servers]. */
    val allServers: Boolean = true,
    val servers: List<String> = emptyList(),
    val hue: String? = null,
    /** What the agent had where the form shows nothing for it: kept as it was. */
    val had: ChatConfig? = null,
    val hadApps: List<String>? = null,
    val hadServers: List<String>? = null,
) {
    val trimmedName: String get() = name.trim()

    fun canSaveCloud(offer: uniffi.wavex_core.CloudAgentOffer?): Boolean {
        if (place != AgentPlace.CLOUD || offer == null || offer.home != homeDeviceId || offer.models.isEmpty()) return false
        return harness == null && model == null || offer.models.any { it.harness == harness && (model == null || it.id == model) }
    }

    /**
     * The config a save writes: what the agent had, with the harness, the
     * model, the reasoning and the access as set here. None while no harness
     * is chosen: a config names its harness.
     */
    val config: ChatConfig?
        get() {
            val harness = harness ?: return null
            val kept = had
            val sameHarness = kept != null && kept.harness == harness
            val base = if (sameHarness && kept != null) kept.copy() else ChatConfig(harness, null, null, emptyMap(), SandboxLevel.WORKSPACE_WRITE, null)
            // A model's own options go with that model.
            val options = if (sameHarness && kept?.model == model) base.modelOptions else emptyMap()
            return base.copy(model = model, reasoning = reasoning, access = access, modelOptions = options)
        }

    /**
     * The agent as `saveAgent` takes it. [appsListed] and [serversListed] are
     * the ids the page could list, or null where it couldn't: then what the
     * agent had stays, and one it has that isn't listed stays as well.
     */
    fun draft(making: Boolean, appsListed: List<String>?, serversListed: List<String>?): AgentDraft {
        val emoji = emoji.trim()
        val role = role.trim()
        var allowedApps = hadApps
        if (appsListed != null) {
            val kept = hadApps.orEmpty().filter { it !in appsListed }
            val chosen = appsListed.filter { it in apps } + kept
            allowedApps = chosen.ifEmpty { null }
        }
        val allowedServers: List<String>? = when {
            allServers -> null
            serversListed != null -> serversListed.filter { it in servers } + hadServers.orEmpty().filter { it !in serversListed }
            else -> hadServers ?: servers
        }
        return AgentDraft(
            name = trimmedName,
            role = role.ifEmpty { null },
            instructions = instructions,
            config = config,
            homeDeviceId = if (making || place == AgentPlace.CLOUD) homeDeviceId else null,
            place = place,
            groupId = groupId,
            voice = voice,
            emoji = if (emoji.isEmpty()) null else firstGrapheme(emoji),
            hue = hue,
            chief = chief,
            allowedIntegrations = if (place == AgentPlace.CLOUD) null else allowedApps,
            allowedServers = allowedServers,
        )
    }

    companion object {
        fun of(agent: AgentView) = AgentForm(
            name = agent.name,
            role = agent.role ?: "",
            emoji = agent.emoji ?: "",
            groupId = agent.groupId,
            instructions = agent.instructions,
            homeDeviceId = agent.homeDeviceId,
            place = agent.place,
            harness = agent.config?.harness,
            model = agent.config?.model,
            reasoning = agent.config?.reasoning,
            access = agent.config?.access,
            voice = agent.voice,
            chief = agent.chiefMarked,
            apps = agent.allowedIntegrations.orEmpty(),
            allServers = agent.allowedServers == null,
            servers = agent.allowedServers.orEmpty(),
            hue = agent.hue,
            had = agent.config,
            hadApps = agent.allowedIntegrations,
            hadServers = agent.allowedServers,
        )
    }
}

internal fun firstGrapheme(text: String): String {
    val breaks = BreakIterator.getCharacterInstance()
    breaks.setText(text)
    val end = breaks.next()
    return if (end == BreakIterator.DONE) text else text.substring(0, end)
}

/** One emoji: the one typed last, so typing another replaces it. */
internal fun lastGrapheme(text: String): String {
    val t = text.trim()
    if (t.isEmpty()) return ""
    val breaks = BreakIterator.getCharacterInstance()
    breaks.setText(t)
    val end = breaks.last()
    val start = breaks.previous()
    return if (start == BreakIterator.DONE) t else t.substring(start, end)
}

/** One write of a task's lane and its place there. */
data class LaneWrite(val chatId: String, val lane: TaskLane?, val rank: String)

/**
 * What a registry row can carry; the engine and the edge hold the same figure
 * (`MAX_AGENT_INSTRUCTIONS_UNITS`) and measure as [instructionUnits] does.
 */
internal const val MAX_INSTRUCTIONS = 12_000

/**
 * How long instructions are as the engine counts them: as JSON text without
 * its quotes. An escaped character counts two, another control character
 * six, one past the first plane two, any other one.
 */
internal fun instructionUnits(text: String): Int {
    var n = 0
    var i = 0
    while (i < text.length) {
        val code = text.codePointAt(i)
        n += when {
            code == 0x22 || code == 0x5C || code == 0x08 || code == 0x0C || code == 0x0A || code == 0x0D || code == 0x09 -> 2
            code < 0x20 -> 6
            code >= 0x10000 -> 2
            else -> 1
        }
        i += Character.charCount(code)
    }
    return n
}

internal fun instructionsCounter(text: String): String {
    val f = NumberFormat.getIntegerInstance(Locale.US)
    return "${f.format(instructionUnits(text))} / ${f.format(MAX_INSTRUCTIONS)}"
}

// Places in a lane

private fun digit(s: String, i: Int): Int? = if (i < s.length) (s[i].code - 97).coerceIn(0, 25) else null

/**
 * A text that sorts after [low] and before [high], as the desktop's board
 * makes them; none of either is the start or the end.
 */
internal fun rankBetween(low: String?, high: String?): String {
    val a = low ?: ""
    var b: String? = high
    val out = StringBuilder()
    var i = 0
    while (true) {
        val x = digit(a, i) ?: 0
        val y = b?.let { digit(it, i) ?: 26 } ?: 26
        if (y - x > 1) {
            out.append((97 + x + (y - x) / 2).toChar())
            return out.toString()
        }
        out.append((97 + x).toChar())
        // Past the letter where they part, only `low` bounds what follows.
        if (y != x) b = null
        i++
    }
}

/** [count] places in order, all after [low]. */
internal fun ranksAfter(low: String?, count: Int): List<String> {
    val out = ArrayList<String>()
    var last = low
    repeat(count.coerceAtLeast(0)) {
        val next = rankBetween(last, null)
        out += next
        last = next
    }
    return out
}

private fun rankOf(task: AgentTask): String? = task.rank?.takeIf { it.isNotEmpty() }

/** A lane's tasks in the board's order: the ones placed by hand as placed, then the rest, the latest word first. */
internal fun boardOrder(tasks: List<AgentTask>): List<AgentTask> {
    val placed = tasks.filter { rankOf(it) != null }.sortedWith(compareBy<AgentTask>({ rankOf(it) }, { it.chatId }))
    val rest = tasks.filter { rankOf(it) == null }.sortedWith(compareByDescending<AgentTask> { it.lastActivityMs }.thenBy { it.chatId })
    return placed + rest
}

internal fun boardLane(tasks: List<AgentTask>, lane: TaskLane): List<AgentTask> =
    boardOrder(tasks.filter { it.lane == lane })

/**
 * The writes that put [chatId] at the end of [lane], whose tasks (on every
 * agent's board) are [inLane]. Tasks nobody placed come after the placed
 * ones, so those are given the places they already show in first, each
 * keeping the lane it had; then the task takes the next.
 */
internal fun moveToEnd(chatId: String, lane: TaskLane, inLane: List<AgentTask>): List<LaneWrite> {
    val others = boardOrder(inLane.filter { it.chatId != chatId })
    val last = others.mapNotNull(::rankOf).lastOrNull()
    val unplaced = others.filter { rankOf(it) == null }
    val keys = ranksAfter(last, unplaced.size + 1)
    val writes = unplaced.mapIndexed { i, task -> LaneWrite(task.chatId, task.pickedLane, keys[i]) }.toMutableList()
    writes += LaneWrite(chatId, lane, keys.last())
    return writes
}

// Words

internal val PLACE_LABELS = listOf(AgentPlace.HOST to "On the computer", AgentPlace.SANDBOX to "In its own sandbox", AgentPlace.CLOUD to "In the cloud")

internal fun placeLabel(place: AgentPlace): String = PLACE_LABELS.firstOrNull { it.first == place }?.second ?: "On the computer"

/** The computer a new agent goes to when the person lets Wavex pick, as the notes name it. */
internal const val PICKED_COMPUTER = "the computer Wavex picks"

/** How a new agent works where it is made to run on [device]; none for a place it can't be made in. */
internal fun placeNote(place: AgentPlace, device: String): String? = when (place) {
    AgentPlace.HOST -> "In its folder on $device, with what that computer has."
    AgentPlace.SANDBOX -> "In a machine of its own on $device, with its folder shared in."
    else -> null
}

internal const val CLOUD_CREATE = "Creating this agent starts an isolated Cloud machine for its main chat and tasks. No repository is needed. It uses Cloud credits while awake."
internal const val CLOUD_NOTE = "Connected apps are unavailable. Routines do not wake the machine. Files can expire while it sleeps."
internal const val CLOUD_ARCHIVE = "Archiving keeps the Cloud machine and puts it to sleep. Files can expire while it sleeps."
internal const val CLOUD_DELETE = "Deleting this agent removes its Cloud machine and permanently deletes its files. The machine stops using credits when deletion completes."
internal fun canApproveDeletion(place: AgentPlace?) = place != null && place != AgentPlace.UNKNOWN

internal fun cloudWarning(command: uniffi.wavex_core.CloudCommand): String? = when (command) {
    uniffi.wavex_core.CloudCommand.SET_UP -> "Wavex checks for an existing machine first. If none exists, it starts an isolated machine that uses Cloud credits while awake. One credit buys one minute on a small machine. Larger machines cost more."
    uniffi.wavex_core.CloudCommand.START_FRESH -> "Starting fresh permanently deletes the old machine's files. They cannot be recovered. The new machine uses Cloud credits while awake."
    else -> null
}
internal const val WHERE_FIXED = "Where an agent runs is set when it's made."
internal const val DEVICE_DEFAULT = "Device default"
internal const val LET_WAVEX_PICK = "Let Wavex pick"

class AccessMode(val wire: String, val label: String, val hint: String)

/** What its new chats may do without asking, in the wire form the core takes, with the desktop's names for each. */
internal val ACCESS_MODES = listOf(
    AccessMode("supervised", "Supervised", "Ask before commands and file changes."),
    AccessMode("auto-accept-edits", "Auto-accept edits", "Apply edits, ask before other actions."),
    AccessMode("auto", "Auto", "The agent's reviewer approves safe actions; risky ones ask."),
    AccessMode("full-access", "Full access", "Run commands and edits without asking."),
)

/** The levels [harness] honours, as its computer says; every level when it doesn't say (a Wavex from before), or no harness is known. */
internal fun offeredAccess(harness: HarnessInfo?): List<AccessMode> {
    val known = harness?.accessModes.orEmpty()
    return if (known.isEmpty()) ACCESS_MODES else ACCESS_MODES.filter { it.wire in known }
}

internal fun accessLabel(access: String?): String =
    if (access == null) DEVICE_DEFAULT else ACCESS_MODES.firstOrNull { it.wire == access }?.label ?: access

internal val AGENT_HUE_NAMES = listOf(
    "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
)

internal fun titled(s: String): String = s.take(1).uppercase() + s.drop(1)

/** The computer the agent's sandbox lives on, or its home, by name. */
private fun keeper(agent: AgentView): String = agent.sandbox?.keeperDeviceName ?: agent.homeDeviceName ?: "its computer"

internal fun archiveTitle(agent: AgentView) = "Archive ${agent.name}?"

// A new main chat

internal const val BOARD_TITLE = "Board"
internal const val CONTINUE_MENU = "Archive main chat and continue"
internal const val CONTINUE_ACTION = "Archive and continue"

internal fun continueTitle(agent: AgentView) = "Start a new main chat with ${agent.name}?"

internal fun continueBody(agent: AgentView) =
    "The current main chat is archived and stays readable. A new one starts with a handover note that points to it. The memory in ${agent.name}'s folder stays as it is."

/**
 * Why no new main chat was started: the home device's refusal word for word
 * (a turn still running, messages waiting, a question open), else as any
 * other problem.
 */
internal fun continueProblem(e: Throwable): String = (e as? AgentsException.Refused)?.reason ?: agentsProblem(e)

internal fun archiveBody(agent: AgentView): String =
    if (agent.place == AgentPlace.CLOUD) CLOUD_ARCHIVE
    else if (agent.sandbox == null) {
        "Its chats and its folder stay, and you can bring it back from the agents page."
    } else {
        titled("${keeper(agent)} stops its sandbox and keeps the sandbox's disk. After you bring the agent back, start the sandbox again from its page.")
    }

internal fun deleteTitle(agent: AgentView) = "Delete ${agent.name}?"

internal fun deleteBody(agent: AgentView): String {
    if (agent.place == AgentPlace.CLOUD) return CLOUD_DELETE
    if (agent.place == AgentPlace.UNKNOWN) return DELETE_REQUEST_NOTE
    if (agent.sandbox == null) return "Its chats stay as ordinary chats, and its folder stays on its computer."
    val device = keeper(agent)
    return titled("$device deletes its sandbox and the sandbox's disk. Its chats stay as ordinary chats, and its folder stays on $device.")
}

internal fun groupMembers(count: Int): String = when (count) {
    0 -> "No agents"
    1 -> "1 agent"
    else -> "$count agents"
}

internal fun deleteGroupBody(name: String, members: Int): String {
    val rest = when (members) {
        0 -> "It has no agents."
        1 -> "Its agent stays, in no group."
        else -> "Its $members agents stay, in no group."
    }
    return "Delete $name? $rest"
}

/** A sentence the core said, ended as one. */
internal fun sentence(s: String): String {
    val t = s.trim()
    val last = t.lastOrNull() ?: return t
    return if (last in ".!?…") t else "$t."
}

/** Why a change to the agents wasn't made, in words for the person. */
internal fun agentsProblem(e: Throwable): String = when (e) {
    is AgentsException.NotFound -> "It's no longer there: it may have been deleted on another device."
    is AgentsException.InvalidArgument -> sentence(e.reason)
    is AgentsException.Unsupported -> sentence(e.reason)
    is AgentsException.Offline -> sentence(e.reason)
    is AgentsException.Refused -> sentence(e.reason)
    is AgentsException.Network -> "Couldn't reach Wavex. Check your connection and try again."
    is AgentsException.Auth -> "Your sign-in has expired. Sign in again and try once more."
    is AgentsException.Internal -> sentence("Something went wrong: ${e.reason}")
    else -> CloudStore.message(e)
}

// MCP requests

/** The server an MCP request names: its name where it adds one, else the server's id. */
internal fun mcpServer(request: RequestView): String? {
    for (field in listOf("name", "preset", "server")) {
        request.lines.firstOrNull { it.field == field && it.value.isNotEmpty() }?.let { return it.value }
    }
    return request.serverId
}

internal fun mcpTitle(item: NeedsYouItem): String {
    val request = item.request ?: return item.title
    val change = request.mcpChange ?: return item.title
    val server = mcpServer(request)?.let { "MCP server “$it”" } ?: "an MCP server"
    return when (change) {
        McpChangeKind.ADD -> "Add $server"
        McpChangeKind.REMOVE -> "Remove $server"
        McpChangeKind.ENABLE -> "Turn on $server"
        McpChangeKind.DISABLE -> "Turn off $server"
    }
}
