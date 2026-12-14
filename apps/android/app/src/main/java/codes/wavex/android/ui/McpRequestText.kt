package codes.wavex.android.ui

import uniffi.wavex_core.McpRequestDetail
import uniffi.wavex_core.McpServerKind

/**
 * What a request about a device's MCP servers says, in the words the request
 * page shows. A local server is a program the device would start itself, so
 * its whole command is shown before it can be approved.
 */
internal object McpRequestText {
    fun kind(kind: McpServerKind): String = when (kind) {
        McpServerKind.LOCAL -> "Program on that computer"
        McpServerKind.REMOTE -> "Remote server"
        McpServerKind.PRESET -> "Ready-made server"
    }

    /** The facts above the command, label first; empty values are left out. */
    fun facts(detail: McpRequestDetail, deviceName: String?): List<Pair<String, String>> = listOfNotNull(
        detail.kind?.let { "Kind" to kind(it) },
        detail.name?.let { "Name" to it },
        detail.preset?.let { "Preset" to it },
        detail.url?.let { "Address" to it },
        detail.accountLabel?.let { "Account" to it },
        detail.server?.let { "Server" to it },
        detail.enabled?.let { "Change" to if (it) "Turn on" else "Turn off" },
        deviceName?.let { "Computer" to it },
        (detail.chatTitle ?: detail.chatId)?.let { "Asked in" to it },
    )

    /** Said under a local server's command, before the answer. */
    fun runsNote(deviceName: String?): String =
        "If you approve, ${deviceName ?: "that computer"} starts this program and keeps it running as the user Wavex runs as there, with that user's access to its files and network."

    /** Whether this request starts a program on its computer when approved. */
    fun runsCommand(detail: McpRequestDetail?): Boolean =
        detail != null && detail.kind == McpServerKind.LOCAL && detail.commandLine != null
}
