package codes.wavex.android.ui

import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import codes.wavex.android.core.AppModel
import kotlinx.coroutines.launch
import uniffi.wavex_core.IntegrationApp
import uniffi.wavex_core.IntegrationState
import kotlin.coroutines.cancellation.CancellationException

/** The desktop's words for integrations (`settings.integrations` there). */
internal object IntegrationText {
    const val DESCRIPTION = "Connect your accounts in other services, and your agents can work there as you. They read on their own; anything that changes something asks you first."
    const val AGENTS_NOTE = "Which agent may use which app is set on the agent itself."
    const val CONNECT = "Connect"
    const val SIGN_IN = "Sign in"
    const val RECONNECT = "Connect again"
    const val DISCONNECT = "Disconnect"
    const val CONNECT_FAILED = "Couldn't start connecting"
    const val DISCONNECT_FAILED = "Couldn't disconnect"
    const val FAILED_TITLE = "Couldn't load your integrations"
    const val UNAVAILABLE_TITLE = "No integrations here"
    const val UNAVAILABLE_BODY = "Sign in to Wavex to connect your accounts. A workspace that stays on this device has none."
    const val DISCONNECT_BODY = "Your agents can no longer work there, and Wavex gives up its access. You can connect it again at any time."

    fun disconnectTitle(name: String) = "Disconnect $name?"

    fun state(app: IntegrationApp, connecting: Boolean): String =
        if (connecting && app.state != IntegrationState.CONNECTED) {
            "Waiting for you to finish signing in"
        } else {
            when (app.state) {
                IntegrationState.CONNECTED -> "Connected"
                IntegrationState.NOT_CONNECTED -> "Not connected"
                IntegrationState.PENDING -> "Waiting for you to finish signing in"
                IntegrationState.BROKEN -> "No longer works: connect it again"
            }
        }

    /** What the row's button says, or null when it has none but Disconnect. */
    fun action(state: IntegrationState): String? = when (state) {
        IntegrationState.NOT_CONNECTED -> CONNECT
        IntegrationState.PENDING -> SIGN_IN
        IntegrationState.BROKEN -> RECONNECT
        IntegrationState.CONNECTED -> null
    }

    /** Whether the row offers to disconnect: a connection that works, or one that broke. */
    fun canDisconnect(app: IntegrationApp): Boolean =
        app.connectionId != null && (app.state == IntegrationState.CONNECTED || app.state == IntegrationState.BROKEN)

    /** How the person's accounts stand, in a few words, for the Settings row. */
    fun summary(apps: List<IntegrationApp>?): String = when {
        apps.isNullOrEmpty() -> "Accounts in other services"
        apps.any { it.state == IntegrationState.BROKEN } -> "One needs connecting again"
        else -> apps.filter { it.state == IntegrationState.CONNECTED }.joinToString(", ") { it.name }.ifEmpty { "None connected" }
    }
}

/**
 * The person's accounts in other services (Outlook, SharePoint, …): which are
 * connected, connecting one in the browser, and disconnecting one.
 */
@Composable
fun IntegrationsScreen(model: AppModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val workspace by model.workspace.collectAsState()
    var asked by remember { mutableIntStateOf(0) }
    // The core says a change with the workspace; read it again then.
    val view = remember(workspace, asked) { model.integrations() }
    var busy by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var disconnecting by remember { mutableStateOf<IntegrationApp?>(null) }
    val scope = rememberCoroutineScope()

    fun refresh() {
        scope.launch {
            model.refreshIntegrations()
            asked++
        }
    }
    // Opening the page, and back from the browser: the core asks after a
    // sign-in under way by itself, and once more here. An observer added to
    // a resumed page hears ON_RESUME at once, so that is the first ask too.
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_RESUME) refresh()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }

    fun connect(app: IntegrationApp) {
        val client = model.client.value ?: return
        if (busy != null) return
        busy = app.id
        problem = null
        scope.launch {
            try {
                val url = client.connectIntegration(app.id)
                CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(context, Uri.parse(url))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = "${IntegrationText.CONNECT_FAILED}. ${agentsProblem(e)}"
            } finally {
                busy = null
                asked++
            }
        }
    }

    fun disconnect(app: IntegrationApp) {
        val client = model.client.value ?: return
        val connection = app.connectionId ?: return
        if (busy != null) return
        busy = app.id
        problem = null
        scope.launch {
            try {
                client.disconnectIntegration(connection)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = "${IntegrationText.DISCONNECT_FAILED}. ${agentsProblem(e)}"
            } finally {
                busy = null
                asked++
            }
        }
    }

    CloudPage("Integrations", null, onBack) {
        problem?.let { text ->
            item("problem") {
                Text(text, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp))
            }
        }
        when {
            view == null || !view.known -> item("loading") {
                Text(
                    view?.error?.let(::sentence) ?: "Loading…",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
            !view.available || view.apps.isEmpty() -> cloudSection(IntegrationText.UNAVAILABLE_TITLE, key = "none") {
                CloudRow(0, 1, IntegrationText.UNAVAILABLE_TITLE, view.error?.let(::sentence) ?: IntegrationText.UNAVAILABLE_BODY)
            }
            else -> {
                item("intro") {
                    Text(
                        IntegrationText.DESCRIPTION,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                    )
                }
                view.error?.let { error ->
                    item("error") {
                        Text(
                            "${IntegrationText.FAILED_TITLE}. ${sentence(error)}",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp),
                        )
                    }
                }
                cloudSection("Apps", footer = IntegrationText.AGENTS_NOTE, key = "apps") {
                    view.apps.forEachIndexed { i, app ->
                        val action = IntegrationText.action(app.state)
                        CloudRow(
                            i, view.apps.size, app.name,
                            IntegrationText.state(app, connecting = view.connecting == app.id),
                            titleColor = if (app.state == IntegrationState.BROKEN) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified,
                            trailing = {
                                if (busy == app.id) {
                                    androidx.compose.material3.CircularProgressIndicator(Modifier.padding(4.dp).size(20.dp))
                                } else {
                                    Row {
                                        if (action != null) {
                                            TextButton(onClick = { connect(app) }, enabled = busy == null) { Text(action) }
                                        }
                                        if (IntegrationText.canDisconnect(app)) {
                                            TextButton(onClick = { disconnecting = app }, enabled = busy == null) {
                                                Text(IntegrationText.DISCONNECT, color = MaterialTheme.colorScheme.error)
                                            }
                                        }
                                    }
                                }
                            },
                        )
                    }
                }
            }
        }
    }

    disconnecting?.let { app ->
        AlertDialog(
            onDismissRequest = { disconnecting = null },
            title = { Text(IntegrationText.disconnectTitle(app.name)) },
            text = { Text(IntegrationText.DISCONNECT_BODY) },
            confirmButton = {
                TextButton(onClick = {
                    disconnecting = null
                    disconnect(app)
                }) { Text(IntegrationText.DISCONNECT, color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { disconnecting = null }) { Text("Cancel") } },
        )
    }
}
