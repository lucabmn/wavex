package codes.wavex.android.core

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import codes.wavex.android.BuildConfig
import kotlinx.coroutines.CompletableDeferred
import codes.wavex.android.design.Appearance
import codes.wavex.android.design.ThemeMode
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.wavex_core.ConnectivityState
import uniffi.wavex_core.ProjectView
import uniffi.wavex_core.SendState
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.wavex_core.AgentDraft
import uniffi.wavex_core.AgentGroupDraft
import uniffi.wavex_core.AgentHome
import uniffi.wavex_core.AgentsException
import uniffi.wavex_core.AgentsView
import uniffi.wavex_core.HarnessInfo
import uniffi.wavex_core.IntegrationsView
import uniffi.wavex_core.McpServerInfo
import uniffi.wavex_core.ModelInfo
import uniffi.wavex_core.TaskLane
import uniffi.wavex_core.AuthCallback
import uniffi.wavex_core.AuthOrg
import uniffi.wavex_core.ChatConfig
import uniffi.wavex_core.ClientEvent
import uniffi.wavex_core.ClientListener
import uniffi.wavex_core.Connectivity
import uniffi.wavex_core.CoreClient
import uniffi.wavex_core.CoreConfig
import uniffi.wavex_core.Credentials
import uniffi.wavex_core.DemoFixture
import uniffi.wavex_core.DemoOptions
import uniffi.wavex_core.DevicePlacement
import uniffi.wavex_core.DeviceTree
import uniffi.wavex_core.NeedsYou
import uniffi.wavex_core.NeedsYouKind
import uniffi.wavex_core.NewSession
import uniffi.wavex_core.RequestOutcome
import uniffi.wavex_core.RequestView
import uniffi.wavex_core.SandboxLevel
import uniffi.wavex_core.SendRequest
import uniffi.wavex_core.BusyPolicy
import uniffi.wavex_core.SessionRow
import uniffi.wavex_core.SessionTarget
import uniffi.wavex_core.StreamSpeed
import uniffi.wavex_core.TeamListener
import uniffi.wavex_core.TeamView
import uniffi.wavex_core.TranscriptScale
import uniffi.wavex_core.WorkspaceSnapshot
import uniffi.wavex_core.WorktreeSpec
import uniffi.wavex_core.authExchangeCode
import uniffi.wavex_core.authListOrgs
import uniffi.wavex_core.authProductionEdgeUrl
import uniffi.wavex_core.authRefresh
import uniffi.wavex_core.parseAuthCallback
import uniffi.wavex_core.workosAuthorizeUrl
import java.io.File
import java.util.UUID

data class LaunchOptions(
    val demo: Boolean = false,
    val fast: Boolean = false,
    val longReply: Boolean = false,
    val big: Boolean = false,
    val huge: Boolean = false,
    val noProjects: Boolean = false,
    val signedOut: Boolean = false,
    val route: String? = null,
    val companion: String? = null,
    val terminalDemo: Boolean = false,
    val cloud: Boolean = false,
    val wallpaper: String? = null,
    val wallpaperEffect: String? = null,
    val voicePreview: Boolean = false,
    val voiceStage: Boolean = false,
    val remoteVoice: Boolean = false,
    val voiceSelfTest: Boolean = false,
    val noRelayLayer: Boolean = false,
    val sendOnOpen: String? = null,
)

/** In-flight reads and replies only ever update the client that started them. */
internal class RequestActivity {
    var refreshing = false
    var askedAt = 0L
    val problems = MutableStateFlow<Map<String, String>>(emptyMap())

    fun retainProblems(waiting: Set<String>) {
        problems.value = problems.value.filterKeys { it in waiting }
    }
}

class AppModel(private val app: Application) {
    private val scope = MainScope()
    private val main = Handler(Looper.getMainLooper())
    private val loginTarget = LoginTarget.forBuild(
        BuildConfig.DEBUG, app.packageName,
        BuildConfig.TEST_EDGE, BuildConfig.TEST_WORKOS_CLIENT, authProductionEdgeUrl(),
    )
    val credentials = CredentialStore(app)
    val wallpaper = WallpaperStore(app)

    val voice: codes.wavex.android.voice.VoiceController by lazy {
        codes.wavex.android.voice.VoiceController(app, client, workspace, agents)
    }

    private val _client = MutableStateFlow<CoreClient?>(null)
    val client: StateFlow<CoreClient?> = _client.asStateFlow()

    private val _workspace = MutableStateFlow<WorkspaceSnapshot?>(null)
    val workspace: StateFlow<WorkspaceSnapshot?> = _workspace.asStateFlow()

    private val _agents = MutableStateFlow<AgentsView?>(null)
    val agents: StateFlow<AgentsView?> = _agents.asStateFlow()

    private val _needsYou = MutableStateFlow<NeedsYou?>(null)
    val needsYou: StateFlow<NeedsYou?> = _needsYou.asStateFlow()

    /**
     * The teams the person is a member of. A team is beside their own account
     * and never part of it: none of this is in the workspace, the agents or
     * what needs the person.
     */
    private val _teams = MutableStateFlow<List<TeamView>>(emptyList())
    val teams: StateFlow<List<TeamView>> = _teams.asStateFlow()

    private val _deviceTree = MutableStateFlow<DeviceTree?>(null)
    val deviceTree: StateFlow<DeviceTree?> = _deviceTree.asStateFlow()

    private val _connectivity = MutableStateFlow<Connectivity?>(null)
    val connectivity: StateFlow<Connectivity?> = _connectivity.asStateFlow()

    private val _sessionEvents = MutableSharedFlow<String>(extraBufferCapacity = 256)
    val sessionEvents: SharedFlow<String> = _sessionEvents

    val orgChoice = MutableStateFlow<Pair<List<AuthOrg>, CompletableDeferred<AuthOrg?>>?>(null)
    val signInError = MutableStateFlow<String?>(null)

    val toasts = MutableSharedFlow<Toast>(extraBufferCapacity = 8)

    fun toast(message: String, action: String? = null, run: (() -> Unit)? = null) {
        toasts.tryEmit(Toast(message, action, run))
    }

    private val settings = app.getSharedPreferences("settings", 0)
    private val _appearance = MutableStateFlow(
        Appearance(
            runCatching { ThemeMode.valueOf(settings.getString("theme", "System")!!) }.getOrDefault(ThemeMode.System),
            settings.getBoolean("dynamicColor", false),
        ),
    )
    val appearance: StateFlow<Appearance> = _appearance.asStateFlow()

    fun setAppearance(value: Appearance) {
        _appearance.value = value
        settings.edit().putString("theme", value.mode.name).putBoolean("dynamicColor", value.dynamicColor).apply()
    }

    private val _groupByProject = MutableStateFlow(settings.getBoolean("groupByProject", false))
    val groupByProject: StateFlow<Boolean> = _groupByProject.asStateFlow()

    fun setGroupByProject(on: Boolean) {
        _groupByProject.value = on
        settings.edit().putBoolean("groupByProject", on).apply()
    }

    private val _collapsed = MutableStateFlow(settings.getStringSet("collapsedGroups", emptySet())!!.toSet())
    val collapsed: StateFlow<Set<String>> = _collapsed.asStateFlow()

    fun setGroupCollapsed(id: String, collapsed: Boolean) {
        _collapsed.value = if (collapsed) _collapsed.value + id else _collapsed.value - id
        settings.edit().putStringSet("collapsedGroups", _collapsed.value).apply()
    }

    val drafts = Drafts(app)

    private val persistsNewSession get() = !launch.demo
    private var volatileNewSessionText = ""

    var newSessionText: String
        get() = if (persistsNewSession) drafts.load(Drafts.NEW_SESSION) else volatileNewSessionText
        set(value) {
            if (persistsNewSession) drafts.save(Drafts.NEW_SESSION, value) else volatileNewSessionText = value
        }

    var newSessionImages: List<codes.wavex.android.ui.StagedImage> = emptyList()

    var lastDraft: NewSessionDraft = storedDraft()
        set(value) {
            field = value
            if (persistsNewSession) {
                settings.edit()
                    .putString("draft.project", value.projectId)
                    .putString("draft.host", value.hostId)
                    .putString("draft.harness", value.harness)
                    .putString("draft.model", value.model)
                    .putString("draft.effort", value.effort)
                    .putBoolean("draft.cloud", value.cloud)
                    .apply()
            }
        }

    private fun storedDraft() = NewSessionDraft(
        projectId = settings.getString("draft.project", null),
        hostId = settings.getString("draft.host", null),
        harness = settings.getString("draft.harness", null) ?: "claude-code",
        model = settings.getString("draft.model", null),
        effort = settings.getString("draft.effort", null),
        cloud = settings.getBoolean("draft.cloud", false),
    )

    var launch = LaunchOptions()
        private set

    val isDemo: Boolean get() = _client.value?.isDemo() == true
    private var refreshScheduled = false
    private var signInJob: Job? = null
    private var authState: String?
        get() = settings.getString("authState", null)
        set(value) = settings.edit().putString("authState", value).apply()

    private val listener = object : ClientListener {
        override fun onEvent(event: ClientEvent) {
            main.post { handle(event) }
        }
    }

    private var teamsScheduled = false

    /** A team reads differently: several changes in a row are read once. */
    private val teamListener = object : TeamListener {
        override fun onTeamChanged(orgId: String, revision: ULong) {
            main.post {
                if (teamsScheduled) return@post
                teamsScheduled = true
                main.post {
                    teamsScheduled = false
                    reloadTeams()
                }
            }
        }
    }

    fun boot(options: LaunchOptions) {
        if (_client.value != null) return
        launch = options
        if (options.signedOut && !options.demo) {
            cancelSignIn()
            credentials.clear()
        }
        watchNetwork()
        options.wallpaper?.let { path ->
            if (path == "none") wallpaper.remove() else scope.launch { wallpaper.set(File(path)) }
        }
        options.wallpaperEffect?.let { name ->
            WallpaperStore.effects.firstOrNull { it.name.equals(name, ignoreCase = true) }?.let(wallpaper::setEffect)
        }
        if (options.remoteVoice) voice.forced = true
        if (options.voicePreview && voice.preview() && options.voiceStage) voice.requestStage()
        if (options.voiceSelfTest) voice.selfTest()
        val stored = if (options.demo) null else credentials.stored()
        when {
            options.demo || options.route != null && stored == null -> startDemo()
            stored != null -> start(stored)
        }
        scope.launch {
            while (true) {
                delay(30_000)
                if (inForeground) refreshWorkspace()
            }
        }
    }

    fun demoOptions() = DemoOptions(
        fixture = if (launch.noProjects) DemoFixture.NO_PROJECTS else DemoFixture.STANDARD,
        transcriptScale = when {
            launch.huge -> TranscriptScale.Huge
            launch.big -> TranscriptScale.Big
            else -> TranscriptScale.Normal
        },
        streamSpeed = if (launch.fast) StreamSpeed.FAST else StreamSpeed.REALISTIC,
        longReply = launch.longReply,
    )

    private val coreDir get() = File(app.filesDir, "core")

    private fun claimCoreDir(credentials: Credentials) {
        val owner = when (credentials) {
            is Credentials.WorkOs -> "${credentials.userId}/${credentials.orgId}"
            is Credentials.Dev -> "${credentials.userId}/${credentials.orgId}"
            is Credentials.Demo -> return
        }
        val marker = File(coreDir, ".owner")
        if (runCatching { marker.readText() }.getOrNull() != owner) coreDir.deleteRecursively()
        coreDir.mkdirs()
        marker.writeText(owner)
    }

    private fun start(credentials: Credentials): Boolean {
        val demo = credentials is Credentials.Demo
        if (demo) cancelSignIn()
        val dir = if (demo) File(app.filesDir, "demo") else coreDir
        if (!demo) claimCoreDir(credentials)
        dir.mkdirs()
        val config = CoreConfig(
            edgeUrl = edgeUrl,
            dataDir = dir.path,
            deviceId = deviceId,
            deviceName = deviceName(),
            platform = "android",
            appVersion = app.packageManager.getPackageInfo(app.packageName, 0).versionName ?: "0",
            relayLayer = !launch.noRelayLayer,
        )
        return try {
            val client = CoreClient(config, credentials, listener)
            if (credentials is Credentials.WorkOs) this.credentials.store(credentials)
            requestActivity = RequestActivity()
            _client.value = client
            client.setTeamListener(teamListener)
            reloadTeams()
            client.setNetworkOnline(networkPath.online)
            requestsPeeked = false
            requestsLive = requestWatchers > 0
            if (requestsLive) client.setRequestsLive(true)
            refreshWorkspace()
            client.preloadSessions()
            cloud.refresh()
            if (!demo) backfillProfile()
            true
        } catch (e: Exception) {
            Log.e("Wavex", "core start failed", e)
            false
        }
    }

    fun startDemo() {
        if (_client.value != null) return
        launch = launch.copy(demo = true)
        start(Credentials.Demo(demoOptions()))
        // Setup can fail after publishing the client. Keep its drafts local while it exists.
        if (_client.value == null) {
            launch = LaunchOptions()
        } else {
            lastDraft = NewSessionDraft()
        }
    }

    private val edgeUrl = loginTarget.edgeUrl

    private val deviceId: String
        get() {
            val prefs = app.getSharedPreferences("device", 0)
            prefs.getString("deviceId", null)?.let { return it }
            val id = "android-" + UUID.randomUUID().toString().take(8)
            prefs.edit().putString("deviceId", id).apply()
            return id
        }

    private fun deviceName(): String =
        Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL

    private fun cancelSignIn() {
        authState = null
        signInJob?.cancel()
        signInJob = null
        orgChoice.value = null
        signInError.value = null
    }

    fun beginSignIn(): String? {
        if (isDemo) return null
        cancelSignIn()
        val state = UUID.randomUUID().toString()
        val url = loginTarget.authorizeUrl(workosAuthorizeUrl(state))
        if (url == null) {
            authState = null
            signInError.value = "Check the test sign-in configuration."
            return null
        }
        authState = state
        return url
    }

    fun handleCallback(url: String) {
        if (isDemo) return
        when (val cb = parseAuthCallback(url)) {
            is AuthCallback.Code -> {
                if (authState == null || cb.state != authState) {
                    signInError.value = "Sign-in was interrupted. Try again."
                    return
                }
                authState = null
                signInJob = scope.launch { signIn(cb.code) }
            }
            is AuthCallback.Error -> signInError.value = cb.description ?: cb.error
            null -> Unit
        }
    }

    private suspend fun signIn(code: String) {
        try {
            val exchange = authExchangeCode(edgeUrl, code)
            currentCoroutineContext().ensureActive()
            val orgs = authListOrgs(edgeUrl, exchange.tokens.accessToken)
            currentCoroutineContext().ensureActive()
            if (orgs.isEmpty()) {
                signInError.value = "This account isn't in an organization yet."
                return
            }
            val org = if (orgs.size == 1) orgs[0] else {
                val choice = CompletableDeferred<AuthOrg?>()
                orgChoice.value = orgs to choice
                choice.await().also { orgChoice.value = null } ?: return
            }
            val tokens = authRefresh(edgeUrl, exchange.tokens.refreshToken, org.organizationId)
            currentCoroutineContext().ensureActive()
            val user = exchange.user
            val name = listOfNotNull(user.firstName, user.lastName).map { it.trim() }.filter { it.isNotEmpty() }.joinToString(" ")
            credentials.profile = CredentialStore.Profile(name.ifEmpty { null }, user.email, org.name)
            if (!start(Credentials.WorkOs(user.id, org.organizationId, tokens))) {
                signInError.value = "Couldn't open your workspace. Try signing in again."
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            currentCoroutineContext().ensureActive()
            signInError.value = e.message ?: "Sign-in failed"
        }
    }

    private fun backfillProfile() {
        val client = _client.value ?: return
        val stored = credentials.stored() as? Credentials.WorkOs ?: return
        if (credentials.profile.orgName != null) return
        scope.launch {
            val orgs = runCatching { authListOrgs(edgeUrl, stored.tokens.accessToken) }.getOrNull() ?: return@launch
            val org = orgs.firstOrNull { it.organizationId == stored.orgId } ?: return@launch
            val profile = credentials.profile
            if (!canBackfillProfile(client, _client.value, stored, credentials.stored(), profile.orgName)) return@launch
            credentials.profile = profile.copy(orgName = org.name)
            refreshWorkspace()
        }
    }

    fun signOut() = signOutLocally(forget = true)

    private fun signOutLocally(forget: Boolean) {
        voice.signOut()
        val wasDemo = isDemo
        endDeliveryHold()
        lastDeliveryActivity = 0L
        terminals.signOut()
        cloud.reset()
        _client.value?.setTeamListener(null)
        _client.value?.shutdown()
        _client.value = null
        _teams.value = emptyList()
        _workspace.value = null
        _agents.value = null
        _needsYou.value = null
        _deviceTree.value = null
        requestActivity = RequestActivity()
        requestsPeeked = false
        requestsLive = false
        _connectivity.value = null
        if (!wasDemo) {
            credentials.clear()
            if (forget) coreDir.deleteRecursively()
        }
        lastDraft = if (wasDemo) storedDraft() else NewSessionDraft()
        newSessionText = ""
        newSessionImages = emptyList()
        if (wasDemo) launch = LaunchOptions()
    }

    val accountName: String
        get() = when {
            isDemo -> "Demo"
            _client.value == null -> "Signed out"
            else -> credentials.profile.let { it.name ?: it.email ?: "Signed in" }
        }

    val accountDetail: String
        get() = if (isDemo) "Offline demo workspace" else credentials.profile.let { p ->
            listOfNotNull(if (p.name != null) p.email else null, p.orgName).joinToString(" · ").ifEmpty { "Wavex account" }
        }

    private fun handle(event: ClientEvent) {
        when (event) {
            is ClientEvent.WorkspaceChanged -> scheduleRefresh()
            is ClientEvent.SessionChanged -> _sessionEvents.tryEmit(event.chatId)
            is ClientEvent.ComposerChanged -> _sessionEvents.tryEmit(event.chatId)
            is ClientEvent.ConnectivityChanged -> _connectivity.value = event.connectivity
            is ClientEvent.AuthRefreshed -> credentials.updateTokens(event.tokens)
            is ClientEvent.AuthExpired -> signOutLocally(forget = false)
        }
    }

    private fun scheduleRefresh() {
        if (refreshScheduled) return
        refreshScheduled = true
        main.post {
            refreshScheduled = false
            refreshWorkspace()
        }
    }

    fun refreshWorkspace() {
        val client = _client.value ?: return
        val workspace = client.workspace()
        _workspace.value = workspace
        _agents.value = client.agents()
        val needs = client.needsYou()
        _needsYou.value = needs
        if (requestActivity.problems.value.isNotEmpty()) requestActivity.retainProblems(needs.items.map { it.id }.toSet())
        _deviceTree.value = client.deviceTree()
        sweepFreshSideChats()
        peekRequests(workspace)
    }

    private var requestActivity = RequestActivity()
    private var requestWatchers = 0
    private var requestsLive = false
    private var requestsPeeked = false

    private val settleRequests = Runnable {
        val live = requestWatchers > 0
        if (live != requestsLive) {
            requestsLive = live
            _client.value?.setRequestsLive(live)
            if (live) {
                requestsPeeked = true
                refreshRequests(force = true)
            }
        }
    }

    /**
     * Follows the requests on the person's computers until [unwatchRequests]:
     * the core's switch is one for the whole app, so the pages that show
     * requests are counted here.
     */
    fun watchRequests() {
        requestWatchers++
        main.removeCallbacks(settleRequests)
        settleRequests.run()
    }

    /**
     * One page often hands over to the next, and Compose leaves the old one
     * before or after it enters the new: following stops only once nobody
     * took over.
     */
    fun unwatchRequests() {
        requestWatchers = (requestWatchers - 1).coerceAtLeast(0)
        main.removeCallbacks(settleRequests)
        if (requestWatchers == 0) main.postDelayed(settleRequests, 500)
    }

    /**
     * The Agents button counts what waits on the person's computers before
     * its page was ever opened: one read each time the app comes forward,
     * once a computer is there to ask. The page itself follows live.
     */
    private fun peekRequests(workspace: WorkspaceSnapshot) {
        if (requestsPeeked || requestWatchers > 0 || !inForeground) return
        if (workspace.devices.none { it.online && it.isExecutionHost && !it.isSelf }) return
        requestsPeeked = refreshRequests(force = true)
    }

    /**
     * One read of what the person's computers hold for them. Says whether it
     * went out: a read just made, or one still under way, isn't repeated.
     */
    fun refreshRequests(force: Boolean = false): Boolean {
        val client = _client.value ?: return false
        val activity = requestActivity
        if (activity.refreshing) return false
        val now = SystemClock.elapsedRealtime()
        if (activity.askedAt != 0L && now - activity.askedAt < (if (force) 2_000L else 20_000L)) return false
        activity.refreshing = true
        activity.askedAt = now
        scope.launch {
            try {
                client.refreshRequests()
                if (_client.value === client) refreshWorkspace()
            } catch (e: kotlin.coroutines.cancellation.CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w("Wavex", "refresh requests failed", e)
            } finally {
                activity.refreshing = false
                activity.askedAt = SystemClock.elapsedRealtime()
            }
        }
        return true
    }

    fun messageAgent(agentId: String, text: String) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        client.messageAgent(agentId, SendRequest(text, emptyList(), null, BusyPolicy.QUEUE))
        noteDeliveryActivity()
        refreshWorkspace()
    }

    fun setDevicePlacement(deviceId: String, placement: DevicePlacement): Boolean {
        val client = _client.value ?: return false
        return try {
            client.setDevicePlacement(deviceId, placement)
            refreshWorkspace()
            true
        } catch (e: Exception) {
            Log.w("Wavex", "device placement failed", e)
            false
        }
    }

    fun dismissNeeds(chatId: String) = attempt("dismiss needs") {
        _client.value?.dismissNeeds(chatId)
        refreshWorkspace()
    }

    suspend fun answerRequest(itemId: String, kind: NeedsYouKind, request: RequestView, approve: Boolean): RequestOutcome {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        val activity = requestActivity
        val outcome = when (kind) {
            NeedsYouKind.INTEGRATION_REQUEST -> client.answerIntegrationRequest(request.deviceId, request.id, approve)
            // What a device's Wavex can't take over the relay yet comes back
            // as a sentence; the request stays, with it beside it.
            NeedsYouKind.MCP_REQUEST -> try {
                client.answerMcpRequest(request.deviceId, request.id, approve).also { activity.problems.value = activity.problems.value - itemId }
            } catch (e: AgentsException) {
                if (_client.value === client && _needsYou.value?.items?.any { it.id == itemId } == true) {
                    activity.problems.value = activity.problems.value + (itemId to codes.wavex.android.ui.agentsProblem(e))
                }
                throw e
            }
            NeedsYouKind.AGENT_REQUEST, NeedsYouKind.ASKS, NeedsYouKind.FAILED, NeedsYouKind.DONE ->
                client.answerAgentRequest(request.deviceId, request.id, approve)
        }
        if (_client.value === client) refreshWorkspace()
        return outcome
    }

    /** Why the last answer to a request couldn't be given, by its item, for as long as the request waits. */
    val requestProblems: StateFlow<Map<String, String>> get() = requestActivity.problems

    // Changing agents. Every write changes the workspace here at once; the
    // page that made it reads it back straight away. Failures are thrown for
    // the page to say (`agentsProblem`).

    fun agentHomes(): List<AgentHome> = _client.value?.agentHomes().orEmpty()

    fun integrations(): IntegrationsView? = _client.value?.integrations()

    /** Asks the edge again which apps are connected; read `integrations()` once it is back. */
    suspend fun refreshIntegrations() {
        val client = _client.value ?: return
        try {
            client.refreshIntegrations()
        } catch (e: kotlin.coroutines.cancellation.CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w("Wavex", "refresh integrations failed", e)
        }
    }

    suspend fun listMcpServers(deviceId: String): List<McpServerInfo> {
        val client = _client.value ?: throw AgentsException.Internal("Not signed in")
        return client.listMcpServers(deviceId)
    }

    suspend fun harnesses(deviceId: String): List<HarnessInfo> {
        val client = _client.value ?: return emptyList()
        return client.listHarnesses(deviceId).filter { it.offered }
    }

    suspend fun models(deviceId: String, harness: String): List<ModelInfo> {
        val client = _client.value ?: return emptyList()
        return client.listModels(deviceId, harness)
    }

    private inline fun <T> written(body: (CoreClient) -> T): T {
        val client = _client.value ?: throw AgentsException.Internal("Not signed in")
        val value = body(client)
        refreshWorkspace()
        return value
    }

    fun saveAgent(id: String?, draft: AgentDraft): String = written { it.saveAgent(id, draft) }

    fun setAgentArchived(id: String, archived: Boolean) = written { it.setAgentArchived(id, archived) }

    fun deleteAgent(id: String) = written { it.deleteAgent(id) }

    /** Archives the agent's main chat and starts a new one with a handover note, on its home device; returns the new one's id. */
    suspend fun archiveAndContinueMainChat(id: String): String = written { it.archiveAndContinueMainChat(id).mainChatId }

    fun saveAgentGroup(id: String?, draft: AgentGroupDraft): String = written { it.saveAgentGroup(id, draft) }

    fun deleteAgentGroup(id: String) = written { it.deleteAgentGroup(id) }

    fun createAgentTask(agentId: String, title: String?): String = written { it.createAgentTask(agentId, title) }

    /**
     * Puts the task at the end of [lane] on the board, as the desktop's board
     * would: the ones there nobody placed take the places they show in first.
     */
    fun moveTask(chatId: String, lane: TaskLane) {
        val all = _agents.value?.agents.orEmpty().flatMap { it.tasks }
        val writes = codes.wavex.android.ui.moveToEnd(chatId, lane, all.filter { it.lane == lane })
        written { client -> writes.forEach { client.setTaskLane(it.chatId, it.lane, it.rank) } }
    }

    private var inForeground = true

    private val rest = object : Runnable {
        override fun run() {
            if (inForeground) return
            if (voice.live) main.postDelayed(this, REST_RECHECK_MS) else _client.value?.onBackgroundIdle()
        }
    }

    fun onForeground() {
        inForeground = true
        main.removeCallbacks(rest)
        endDeliveryHold()
        _client.value?.onForeground()
        requestsPeeked = requestWatchers > 0
        refreshWorkspace()
        reloadTeams()
    }

    fun reloadTeams() {
        _teams.value = _client.value?.teams().orEmpty()
    }

    /** Asks the teams again now, for a page that just opened or was pulled. */
    fun askTeams() {
        val client = _client.value ?: return
        client.refreshTeams()
        reloadTeams()
    }

    /**
     * After something was asked of a team: what the team has now, whether it
     * was done or not.
     */
    private fun reloadTeam(client: CoreClient, orgId: String) {
        if (_client.value !== client) return
        val fresh = client.team(orgId)
        val next = _teams.value.toMutableList()
        val at = next.indexOfFirst { it.orgId == orgId }
        when {
            at >= 0 && fresh != null -> next[at] = fresh
            at >= 0 -> next.removeAt(at)
            fresh != null -> next += fresh
        }
        _teams.value = next
    }

    /** Starts a chat of the member's own with a team's agent; its chat id. */
    suspend fun startTeamChat(orgId: String, agentId: String): String {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            return client.startTeamChat(orgId, agentId, null)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    suspend fun renameTeamChat(orgId: String, chatId: String, title: String) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            client.renameTeamChat(orgId, chatId, title)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    suspend fun archiveTeamChat(orgId: String, chatId: String, archived: Boolean) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            client.archiveTeamChat(orgId, chatId, archived)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    suspend fun deleteTeamChat(orgId: String, chatId: String) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            client.deleteTeamChat(orgId, chatId)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    /** Whether a team's agent may read the member's connected accounts. */
    suspend fun setTeamConsent(orgId: String, agentId: String, consent: Boolean) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            client.setTeamConsent(orgId, agentId, consent)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    /**
     * The member's yes for exactly the apps the page showed them. A yes said
     * again only adds to what it was for.
     */
    suspend fun consentToTeamApps(orgId: String, agentId: String, apps: List<String>) {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        try {
            client.consentToTeamApps(orgId, agentId, apps)
        } finally {
            reloadTeam(client, orgId)
        }
    }

    /** Not waited on: a refusal only shows in the chat staying unread. */
    fun markTeamChatSeen(orgId: String, chatId: String) {
        attempt("team seen") { _client.value?.markTeamChatSeen(orgId, chatId) }
        reloadTeams()
    }

    private var lastDeliveryActivity = 0L

    fun noteDeliveryActivity() {
        lastDeliveryActivity = SystemClock.elapsedRealtime()
    }

    fun onBackground() {
        inForeground = false
        endDeliveryHold()
        val recent = lastDeliveryActivity != 0L && SystemClock.elapsedRealtime() - lastDeliveryActivity < 120_000
        val pending = _workspace.value?.let { ws ->
            (ws.front.pinned + ws.front.sections.flatMap { it.sessions } + ws.front.recent)
                .any { it.sendState == SendState.SENDING || it.sendState == SendState.QUEUED }
        } == true
        if (_client.value != null && !isDemo && (recent || pending)) DeliveryService.hold(app, 25_000)
        _client.value?.onBackground()
        main.removeCallbacks(rest)
        main.postDelayed(rest, REST_AFTER_MS)
    }

    private fun endDeliveryHold() = DeliveryService.release(app)

    suspend fun refresh(minimum: Long = 600, maximum: Long = 3_000) {
        val started = SystemClock.elapsedRealtime()
        val before = _workspace.value
        onForeground()
        withTimeoutOrNull(maximum) {
            combine(_workspace, _connectivity) { ws, c -> ws to c }.first { (ws, c) ->
                ws != before && c?.state != ConnectivityState.RECONNECTING && c?.state != ConnectivityState.OFFLINE
            }
        }
        val wait = minimum - (SystemClock.elapsedRealtime() - started)
        if (wait > 0) delay(wait)
    }

    private val networkPath = NetworkPathTracker(
        setOnline = {
            Log.i("Wavex", "network: ${if (it) "online" else "no path"}")
            _client.value?.setNetworkOnline(it)
        },
        pathChanged = {
            Log.i("Wavex", "network: path changed")
            _client.value?.networkPathChanged()
        },
    )

    private fun watchNetwork() {
        val cm = app.getSystemService(ConnectivityManager::class.java) ?: return
        networkPath.seed(cm.activeNetwork?.let { n -> cm.getNetworkCapabilities(n)?.let { networkShape(n, it) } })
        cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                val shape = networkShape(network, capabilities)
                main.post { networkPath.update(shape) }
            }

            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                main.post { networkPath.setBlocked(blocked) }
            }

            override fun onLost(network: Network) {
                main.post { networkPath.update(null) }
            }
        })
    }

    private inline fun attempt(what: String, body: () -> Unit) {
        try {
            body()
        } catch (e: Exception) {
            Log.w("Wavex", "$what failed", e)
        }
    }

    fun setPinned(id: String, pinned: Boolean) = attempt("pin") {
        val c = _client.value ?: return
        if (pinned) c.pinSession(id) else c.unpinSession(id)
    }

    fun archive(id: String) {
        attempt("archive") { _client.value?.archiveSession(id) }
        toast("Archived", "Undo") { unarchive(id) }
    }

    fun unarchive(id: String) = attempt("unarchive") { _client.value?.unarchiveSession(id) }
    fun rename(id: String, title: String) = attempt("rename") { _client.value?.renameSession(id, title) }
    fun markSeen(id: String) = attempt("seen") { _client.value?.markSeen(id) }
    fun setSectionCollapsed(id: String, collapsed: Boolean) = attempt("collapse") { _client.value?.setSectionCollapsed(id, collapsed) }
    fun move(id: String, toSection: String?) = attempt("assign") { _client.value?.assignSection(id, toSection) }
    fun movePin(id: String, after: String?, before: String?) = attempt("move pin") { _client.value?.movePin(id, after, before) }
    fun createSection(name: String): String? = try {
        _client.value?.createSection(name)
    } catch (e: Exception) {
        Log.w("Wavex", "section failed", e)
        null
    }
    fun renameSection(id: String, name: String) = attempt("rename section") { _client.value?.renameSection(id, name) }
    fun deleteSection(id: String) = attempt("delete section") { _client.value?.deleteSection(id) }

    fun row(id: String): SessionRow? = _client.value?.sessionRow(id)

    fun delete(id: String) = attempt("delete") {
        _client.value?.deleteSession(id)
        drafts.save(id, "")
        refreshWorkspace()
    }

    fun deviceName(deviceId: String): String =
        _workspace.value?.devices?.firstOrNull { it.id == deviceId }?.name ?: "its computer"

    val cloud = CloudStore(scope, { _client.value }, { refreshWorkspace() })

    val browser = BrowserReturns()

    val cloudOffered: Boolean get() = if (isDemo) launch.cloud else cloud.available

    val terminals = TerminalStore(app) { _client.value }

    fun sideChats(chatId: String): List<SessionRow> =
        codes.wavex.android.ui.sideChatsOf(_client.value?.childSessions(chatId).orEmpty())

    fun interruptChat(chatId: String) {
        val client = _client.value ?: return
        try {
            val handle = client.session(chatId) ?: client.openSession(chatId)
            try {
                handle.interrupt()
            } finally {
                handle.close()
            }
        } catch (e: Exception) {
            Log.w("Wavex", "interrupt failed", e)
            toast("Couldn't stop it")
        }
    }

    fun sessionSubagents(chatId: String): List<uniffi.wavex_core.SubagentRow> {
        val client = _client.value ?: return emptyList()
        if ("--sub--" in chatId) return emptyList()
        val handle = client.session(chatId) ?: runCatching { client.openSession(chatId) }.getOrNull()
        return handle?.subagents().orEmpty()
    }

    private var freshSideChats: Set<String> = settings.getStringSet("freshSideChats", emptySet())!!.toSet()
        set(value) {
            field = value
            settings.edit().putStringSet("freshSideChats", value).apply()
        }

    fun isFreshSideChat(id: String) = id in freshSideChats
    fun forgetFreshSideChat(id: String) { freshSideChats = freshSideChats - id }

    val openChats = HashSet<String>()

    private fun sweepFreshSideChats() {
        if (freshSideChats.isEmpty()) return
        val now = System.currentTimeMillis()
        for (id in freshSideChats) {
            val row = row(id) ?: continue
            if (row.preview != null) {
                forgetFreshSideChat(id)
            } else if (id !in openChats && now - row.createdAtMs > 60_000) {
                forgetFreshSideChat(id)
                delete(id)
            }
        }
    }

    fun createSideChat(parentId: String): String? = try {
        _client.value?.createSideChat(parentId)?.also {
            freshSideChats = freshSideChats + it
            refreshWorkspace()
        }
    } catch (e: Exception) {
        Log.w("Wavex", "side chat failed", e)
        null
    }

    suspend fun forkSideChat(sourceId: String): String {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        return client.forkSideChat(sourceId).also { refreshWorkspace() }
    }

    val composerSinks = HashMap<String, (String) -> Unit>()

    fun appendToComposer(chatId: String, text: String) {
        composerSinks[chatId]?.let { return it(text) }
        val draft = drafts.load(chatId)
        drafts.save(chatId, if (draft.isEmpty()) text else draft + "\n" + text)
    }

    private var unsentCloudChat: Pair<String, String>? = null

    suspend fun createCloudSession(draft: NewSessionDraft, text: String, attachments: List<uniffi.wavex_core.OutgoingAttachment>): String {
        val client = _client.value ?: throw uniffi.wavex_core.CoreException.Closed()
        val spaceId = draft.projectId ?: throw uniffi.wavex_core.CoreException.InvalidArgument("Choose a project")
        val config = ChatConfig(draft.harness, draft.model, draft.effort, emptyMap(), SandboxLevel.WORKSPACE_WRITE)
        val key = "$spaceId|${draft.branch.orEmpty()}|${draft.harness}|${draft.model.orEmpty()}"
        val chatId = unsentCloudChat?.takeIf { it.first == key && client.sessionRow(it.second) != null }?.second
            ?: client.createCloudSession(spaceId, config, draft.branch, null).also { unsentCloudChat = key to it }
        client.openSession(chatId).send(SendRequest(text, attachments, null, BusyPolicy.QUEUE))
        unsentCloudChat = null
        noteDeliveryActivity()
        refreshWorkspace()
        return chatId
    }

    fun createSession(draft: NewSessionDraft, text: String, attachments: List<uniffi.wavex_core.OutgoingAttachment> = emptyList()): String? {
        val client = _client.value ?: return null
        val target = when {
            draft.projectId != null -> SessionTarget.Project(draft.projectId)
            draft.hostId != null -> SessionTarget.Projectless(draft.hostId)
            else -> return null
        }
        val config = ChatConfig(draft.harness, draft.model, draft.effort, emptyMap(), SandboxLevel.WORKSPACE_WRITE)
        return try {
            val chatId = client.createSession(NewSession(target, config, if (draft.worktree) null else draft.branch, null, null))
            val handle = client.openSession(chatId)
            val project = _workspace.value?.projects?.firstOrNull { it.id == draft.projectId }
            val worktree = if (draft.worktree && project != null) WorktreeSpec(project.path, draft.branch ?: "HEAD", project.id) else null
            handle.send(SendRequest(text, attachments, worktree, BusyPolicy.QUEUE))
            noteDeliveryActivity()
            refreshWorkspace()
            chatId
        } catch (e: Exception) {
            Log.w("Wavex", "create session failed", e)
            null
        }
    }
}

private const val REST_AFTER_MS = 30_000L
private const val REST_RECHECK_MS = 60_000L

class Toast(val message: String, val action: String? = null, val run: (() -> Unit)? = null)

data class ProjectGroup(val id: String, val name: String, val sessions: List<SessionRow>)

fun projectGroups(rows: List<SessionRow>, projects: List<ProjectView>): List<ProjectGroup> {
    val byId = HashMap<String, ProjectView>()
    for (p in projects) byId.putIfAbsent(p.id, p)
    val groups = LinkedHashMap<String, Pair<String, MutableList<SessionRow>>>()
    for (row in rows) {
        val ref = row.project
        val (id, name) = if (ref != null) {
            val project = byId[ref.id]
            ("project:" + (project?.groupKey ?: ref.id)) to (project?.groupName ?: ref.name)
        } else {
            ("home:" + row.deviceId) to (row.deviceName?.let { "Home · $it" } ?: "Home")
        }
        groups.getOrPut(id) { name to mutableListOf() }.second.add(row)
    }
    return groups.map { (id, v) -> ProjectGroup(id, v.first, v.second) }
}

data class NewSessionDraft(
    val projectId: String? = null,
    val hostId: String? = null,
    val harness: String = "claude-code",
    val model: String? = null,
    val effort: String? = null,
    val branch: String? = null,
    val worktree: Boolean = false,
    val cloud: Boolean = false,
)
