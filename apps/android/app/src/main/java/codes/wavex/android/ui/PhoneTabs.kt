package codes.wavex.android.ui

import androidx.compose.foundation.layout.size
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons

/** The pages a phone keeps side by side in its tab bar; a call is a tab too, but opens over them. */
internal enum class PhoneTab { Agents, Chats, Settings }

internal object PhoneTabText {
    const val AGENTS = "Agents"
    const val CHATS = "Chats"
    const val VOICE = "Voice"
    const val ON_CALL = "On call"
    const val SETTINGS = "Settings"

    /** What the Agents tab's badge reads: nothing when nobody waits, at most "99+". */
    fun badge(urgent: Int): String? = when {
        urgent <= 0 -> null
        urgent > 99 -> "99+"
        else -> "$urgent"
    }

    fun agentsDescription(urgent: Int): String = if (urgent > 0) "$AGENTS, $urgent need you" else AGENTS
}

/**
 * The phone's tab bar: Agents (with how many urgent things wait under
 * Needs you), Chats, Voice when a call can be made or one runs, and Settings.
 * Voice never becomes the selected tab: it opens the call over the others,
 * or asks where to place one when no device is chosen yet.
 */
@Composable
internal fun PhoneTabBar(
    model: AppModel,
    tab: PhoneTab,
    onSelect: (PhoneTab) -> Unit,
    onVoice: () -> Unit,
    onVoiceSettings: () -> Unit,
) {
    val needs by model.needsYou.collectAsState()
    val urgent = needs?.urgentCount?.toInt() ?: 0
    val voice = model.voice
    val call by voice.snapshot.collectAsState()
    val voiceVisible = codes.wavex.android.voice.rememberVoiceVisible(voice)
    var picker by remember { mutableStateOf(false) }
    NavigationBar {
        NavigationBarItem(
            selected = tab == PhoneTab.Agents,
            onClick = { onSelect(PhoneTab.Agents) },
            icon = {
                BadgedBox(badge = { PhoneTabText.badge(urgent)?.let { Badge(containerColor = MaterialTheme.colorScheme.primary) { Text(it) } } }) {
                    ZIcon(ZIcons.Bot, null, Modifier.size(24.dp))
                }
            },
            label = { Text(PhoneTabText.AGENTS) },
            modifier = Modifier.semantics { contentDescription = PhoneTabText.agentsDescription(urgent) },
        )
        NavigationBarItem(
            selected = tab == PhoneTab.Chats,
            onClick = { onSelect(PhoneTab.Chats) },
            icon = { ZIcon(ZIcons.TabSessions, null, Modifier.size(24.dp)) },
            label = { Text(PhoneTabText.CHATS) },
        )
        if (voiceVisible) {
            NavigationBarItem(
                selected = false,
                onClick = { if (voice.open()) onVoice() else picker = true },
                icon = { ZIcon(ZIcons.Mic, null, Modifier.size(24.dp)) },
                label = { Text(if (call.live) PhoneTabText.ON_CALL else PhoneTabText.VOICE) },
            )
        }
        NavigationBarItem(
            selected = tab == PhoneTab.Settings,
            onClick = { onSelect(PhoneTab.Settings) },
            icon = { ZIcon(ZIcons.TabSettings, null, Modifier.size(24.dp)) },
            label = { Text(PhoneTabText.SETTINGS) },
        )
    }
    if (picker) {
        codes.wavex.android.voice.VoiceHostPicker(
            voice,
            onDismiss = { picker = false },
            onStarted = onVoice,
            onOpenSettings = onVoiceSettings,
        )
    }
}
