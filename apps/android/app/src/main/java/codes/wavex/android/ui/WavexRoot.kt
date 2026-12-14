package codes.wavex.android.ui

import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.dp
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import kotlinx.coroutines.launch
import codes.wavex.android.core.AppModel
import codes.wavex.android.design.ZIcon
import codes.wavex.android.design.ZIcons
import codes.wavex.android.design.WavexTheme

@Composable
fun WavexRoot(model: AppModel) {
    val appearance by model.appearance.collectAsState()
    WavexTheme(appearance) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            val client by model.client.collectAsState()
            // Only a fresh launcher entry can offer news. A restored activity may have
            // an open editor, dialog or back stack, even when its route says Home.
            val context = androidx.activity.compose.LocalActivity.current
            var restored by rememberSaveable { mutableStateOf(false) }
            val launchClient = remember { java.lang.ref.WeakReference(client) }
            var news by remember { mutableStateOf(if (restored) null else initialNewsKey(context, model)) }
            androidx.compose.runtime.SideEffect {
                restored = true
                if (client == null || client !== launchClient.get()) news = null
            }
            Box(Modifier.fillMaxSize()) {
                AnimatedContent(client != null, transitionSpec = { fadeIn() togetherWith fadeOut() }, label = "root") { signedIn ->
                    if (signedIn) {
                        MainNav(model, news.takeIf { client != null && client === launchClient.get() }) { news = null }
                    } else SignInScreen(model)
                }
                codes.wavex.android.voice.VoiceHost(model.voice)
            }
        }
    }
}

object Routes {
    const val HOME = "home"
    const val CHAT = "chat/{id}"
    const val NEW = "new"
    const val SEARCH = "search"
    const val SETTINGS = "settings"
    const val ARCHIVED = "archived"
    const val VOICE = "voice"
    const val VOICE_SETTINGS = "voice-settings"
    const val PROVIDERS = "providers?target={target}"
    const val CLOUD = "cloud"
    const val BILLING = "billing"
    const val CLOUD_REPOS = "cloud-repos"
    const val ACCOUNTS = "accounts/{target}?signin={signin}"
    const val AGENTS = "agents"
    const val AGENT = "agent/{id}"
    const val AGENT_NEW = "agent-new"
    const val AGENT_EDIT = "agent-edit/{id}"
    const val AGENT_GROUPS = "agent-groups"
    const val TEAM_AGENT = "team/{org}/{agent}"
    const val REQUEST = "request/{id}"
    const val INTEGRATIONS = "integrations"
    const val WELCOME = "welcome?step={step}"
    const val TERMINAL = "terminal/{chat}?id={id}"
    const val SUBAGENT = "subagent/{parent}/{doc}?title={title}&running={running}"
    fun chat(id: String) = "chat/$id"
    fun providers(target: String?) = "providers" + (target?.let { "?target=${Uri.encode(it)}" } ?: "")
    fun accounts(target: String, signIn: Boolean) = "accounts/${Uri.encode(target)}?signin=$signIn"
    fun agent(id: String) = "agent/${Uri.encode(id)}"
    fun agentEdit(id: String) = "agent-edit/${Uri.encode(id)}"
    fun teamAgent(org: String, agent: String) = "team/${Uri.encode(org)}/${Uri.encode(agent)}"
    fun request(id: String) = "request/${Uri.encode(id)}"
    fun welcome(step: String?) = "welcome" + (step?.let { "?step=${Uri.encode(it)}" } ?: "")
    fun terminal(chat: String, id: String?) = "terminal/${Uri.encode(chat)}" + (id?.let { "?id=${Uri.encode(it)}" } ?: "")
    fun subagent(parent: String, doc: String, title: String, running: Boolean) =
        "subagent/${Uri.encode(parent)}/${Uri.encode(doc)}?title=${Uri.encode(title)}&running=$running"
}

@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun MainNav(model: AppModel, news: String?, closeNews: () -> Unit) {
    val nav = rememberNavController()
    val context = androidx.compose.ui.platform.LocalContext.current
    androidx.compose.foundation.layout.BoxWithConstraints(Modifier.fillMaxSize()) {
    val wide = maxWidth >= 700.dp && maxHeight >= 480.dp
    val roomy = maxWidth >= 1100.dp
    val sidebarWidth = if (maxWidth < 1000.dp) 320.dp else 380.dp
    val shell = remember { TabletShellState() }
    var phoneTab by rememberSaveable { mutableStateOf(PhoneTab.Chats) }
    val open: (String) -> Unit = { id ->
        if (wide) {
            shell.select(id)
            // A team's chat has no companions: the column closes instead of following.
            if (teamChatOf(model.teams.value, id) != null) shell.hideInspector()
        } else {
            nav.navigate(Routes.chat(id))
        }
    }
    LaunchedEffect(wide) {
        if (!wide) {
            val id = shell.selected ?: return@LaunchedEffect
            shell.select(null)
            nav.navigate(Routes.chat(id))
        } else {
            val entry = nav.currentBackStackEntry ?: return@LaunchedEffect
            if (entry.destination.route == Routes.CHAT) {
                val id = entry.arguments?.getString("id")
                nav.popBackStack(Routes.HOME, inclusive = false)
                shell.select(id)
            }
        }
    }
    LaunchedEffect(Unit) {
        val route = model.launch.route ?: return@LaunchedEffect
        val parts = route.split(':')
        when (parts[0]) {
            "new" -> if (wide) shell.newSession() else nav.navigate(Routes.NEW)
            "search" -> if (wide) shell.searching = true else nav.navigate(Routes.SEARCH)
            "settings", "more" -> if (wide) shell.settings = Routes.SETTINGS else phoneTab = PhoneTab.Settings
            "archived" -> nav.navigate(Routes.ARCHIVED)
            "agents" -> {
                val target = if (parts.size > 1) Routes.agent(route.removePrefix("agents:")) else Routes.AGENTS
                when {
                    wide -> shell.settings = target
                    parts.size > 1 -> {
                        phoneTab = PhoneTab.Agents
                        nav.navigate(target)
                    }
                    else -> phoneTab = PhoneTab.Agents
                }
            }
            "chat" -> open(route.removePrefix("chat:"))
            "welcome" -> nav.navigate(Routes.welcome(parts.getOrNull(1)))
            "cloud", "billing", "providers", "accounts" -> {
                val target = when {
                    parts[0] == "cloud" && parts.getOrNull(1) == "billing" -> Routes.BILLING
                    parts[0] == "cloud" && parts.getOrNull(1) == "repos" -> Routes.CLOUD_REPOS
                    parts[0] == "cloud" -> Routes.CLOUD
                    parts[0] == "billing" -> Routes.BILLING
                    parts[0] == "providers" -> Routes.providers(parts.getOrNull(1))
                    else -> Routes.accounts(route.removePrefix("accounts:"), signIn = false)
                }
                if (wide) shell.settings = target else nav.navigate(target)
            }
        }
    }
    val client by model.client.collectAsState()
    LaunchedEffect(client) {
        if (client != null && model.launch.route == null && shouldShowOnboarding(context, model)) nav.navigate(Routes.welcome(null))
    }
    LaunchedEffect(Unit) {
        model.voice.stageRequests.collect {
            if (nav.currentDestination?.route != Routes.VOICE) nav.navigate(Routes.VOICE) { launchSingleTop = true }
        }
    }
    var companionPending by rememberSaveable { mutableStateOf(model.launch.companion) }
    var sendPending by rememberSaveable { mutableStateOf(model.launch.sendOnOpen) }

    @Composable
    fun Session(id: String, onBack: () -> Unit, beside: Boolean = false) {
        val launchChat = model.launch.route?.removePrefix("chat:")
        SessionScreen(
            model,
            id,
            onBack = onBack,
            onOpenVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
            onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
            onOpenSideChat = { side -> if (beside) shell.push(id, InspectorPage.SideChat(side)) else nav.navigate(Routes.chat(side)) },
            onOpenChat = { chat -> if (beside) shell.select(chat) else nav.navigate(Routes.chat(chat)) },
            onOpenTerminal = { chat, terminal -> if (beside) shell.push(chat, InspectorPage.Terminal(terminal)) else nav.navigate(Routes.terminal(chat, terminal)) },
            onOpenSubagent = { parent, doc, title, running ->
                if (beside) shell.push(id, InspectorPage.Subagent(parent, doc, title, running)) else nav.navigate(Routes.subagent(parent, doc, title, running))
            },
            openCompanion = companionPending?.takeIf { id == launchChat }?.also { companionPending = null },
            sendOnOpen = sendPending?.takeIf { id == launchChat }?.also { sendPending = null },
            onOpenAccounts = { target, signIn -> nav.navigate(Routes.accounts(target.encode(), signIn)) },
            onOpenBilling = { if (wide) shell.settings = Routes.BILLING else nav.navigate(Routes.BILLING) },
            onShowCompanions = if (beside) ({ section -> shell.toggleCompanions(id, section) }) else null,
        )
    }

    Box(
        Modifier.fillMaxSize().onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown || !(e.isCtrlPressed || e.isMetaPressed)) return@onPreviewKeyEvent false
            // A team's chat has no terminal and no companions to open.
            val chat = (if (wide) shell.selected else nav.currentBackStackEntry?.takeIf { it.destination.route == Routes.CHAT }?.arguments?.getString("id"))
                ?.takeIf { teamChatOf(model.teams.value, it) == null }
            when {
                e.key == Key.N -> true.also { if (wide) shell.newSession() else nav.navigate(Routes.NEW) }
                e.key == Key.F && e.isShiftPressed -> true.also { if (wide) shell.searching = true else nav.navigate(Routes.SEARCH) }
                e.key == Key.B && wide -> true.also { shell.sidebar = !shell.sidebar }
                e.key == Key.J && chat != null -> true.also {
                    val live = model.terminals.tabs(chat).firstOrNull { it.isLive }?.ref?.id
                    if (wide) shell.push(chat, InspectorPage.Terminal(live)) else nav.navigate(Routes.terminal(chat, live))
                }
                e.key == Key.Zero && e.isAltPressed && chat != null && wide -> true.also { shell.toggleCompanions(chat, null) }
                else -> false
            }
        },
    ) {
    NavHost(nav, startDestination = Routes.HOME) {
        composable(Routes.HOME) {
            if (news != null) {
                val voice by model.voice.snapshot.collectAsState()
                val permission by model.voice.permissionRequest.collectAsState()
                val idle = !voice.live && permission == null && phoneTab == PhoneTab.Chats &&
                    shell.selected == null && shell.settings == null && !shell.searching &&
                    shell.draftToken == 0 && !shell.inspectorShown && nav.currentDestination?.route == Routes.HOME
                if (idle) {
                    ReleaseNewsDialog(news) { tab ->
                        closeNews()
                        if (tab != null && !model.voice.live && nav.currentDestination?.route == Routes.HOME) {
                            if (wide) shell.settings = if (tab == PhoneTab.Agents) Routes.AGENTS else Routes.SETTINGS
                            else phoneTab = tab
                        }
                    }
                } else androidx.compose.runtime.SideEffect(closeNews)
            }
            if (!wide) {
                // A phone keeps Agents, Chats and Settings as tabs; whatever opens from one
                // of them (a chat, an agent, a settings page) goes over the bar as before.
                androidx.activity.compose.BackHandler(enabled = phoneTab != PhoneTab.Chats) { phoneTab = PhoneTab.Chats }
                Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                    Box(Modifier.weight(1f).consumeWindowInsets(WindowInsets.navigationBars)) {
                        when (phoneTab) {
                            PhoneTab.Agents -> AgentsScreen(
                                model,
                                onBack = null,
                                onOpenAgent = { id -> nav.navigate(Routes.agent(id)) },
                                onOpenRequest = { id -> nav.navigate(Routes.request(id)) },
                                onOpenChat = open,
                                onOpenTeamAgent = { org, agent -> nav.navigate(Routes.teamAgent(org, agent)) },
                                onNewAgent = { nav.navigate(Routes.AGENT_NEW) },
                                onOpenGroups = { nav.navigate(Routes.AGENT_GROUPS) },
                            )
                            PhoneTab.Chats -> Home(
                                model,
                                open,
                                onSettings = { phoneTab = PhoneTab.Settings },
                                onAgents = { phoneTab = PhoneTab.Agents },
                                onSearch = { nav.navigate(Routes.SEARCH) },
                                onNew = { nav.navigate(Routes.NEW) },
                                onArchived = { nav.navigate(Routes.ARCHIVED) },
                                onVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
                                onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                                inTabs = true,
                            )
                            PhoneTab.Settings -> SettingsScreen(
                                model,
                                onArchived = { nav.navigate(Routes.ARCHIVED) },
                                onOpenVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                                onBack = null,
                                onOpenProviders = { nav.navigate(Routes.providers(null)) },
                                onOpenCloud = { nav.navigate(Routes.CLOUD) },
                                onOpenBilling = { nav.navigate(Routes.BILLING) },
                                onOpenIntegrations = { nav.navigate(Routes.INTEGRATIONS) },
                            )
                        }
                    }
                    PhoneTabBar(
                        model,
                        phoneTab,
                        onSelect = { phoneTab = it },
                        onVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
                        onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                    )
                }
            } else {
                TabletShell(
                    model,
                    shell,
                    roomy = roomy,
                    sidebarWidth = sidebarWidth,
                    sidebar = {
                        if (shell.searching) {
                            SearchScreen(model, onBack = { shell.searching = false }, onOpen = { id ->
                                shell.searching = false
                                open(id)
                            })
                        } else {
                            Home(
                                model,
                                open,
                                selected = shell.selected,
                                onSettings = { shell.settings = Routes.SETTINGS },
                                onAgents = { shell.settings = Routes.AGENTS },
                                onSearch = { shell.searching = true },
                                onNew = { shell.newSession() },
                                onArchived = { shell.settings = Routes.ARCHIVED },
                                onVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
                                onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                            )
                        }
                    },
                    session = { id -> Session(id, onBack = { shell.select(null) }, beside = true) },
                    draft = {
                        NewSessionScreen(
                            model,
                            onClose = null,
                            onCreated = { id -> shell.select(id) },
                            onOpenBilling = { shell.settings = Routes.BILLING },
                            focusOnAppear = shell.draftToken > 0,
                        )
                    },
                    page = { chat, page -> InspectorPageContent(model, shell, chat, page) },
                )
            }
        }
        settingsGraph(
            nav,
            model,
            openChat = { id ->
                nav.popBackStack(Routes.HOME, inclusive = false)
                open(id)
            },
            openAgentChat = { id ->
                if (wide) nav.popBackStack(Routes.HOME, inclusive = false)
                open(id)
            },
        )
        composable(Routes.CHAT) { entry ->
            val id = entry.arguments?.getString("id") ?: return@composable
            Session(id, onBack = { nav.popBackStack() })
        }
        composable(
            Routes.TERMINAL,
            arguments = listOf(navArgument("chat") { type = NavType.StringType }, navArgument("id") { type = NavType.StringType; nullable = true }),
        ) { entry ->
            val chat = entry.arguments?.getString("chat") ?: return@composable
            TerminalScreen(
                model,
                chat,
                terminalId = entry.arguments?.getString("id"),
                onBack = { nav.popBackStack() },
                script = if (model.launch.terminalDemo) TERMINAL_DEMO else emptyList(),
            )
        }
        composable(
            Routes.SUBAGENT,
            arguments = listOf(
                navArgument("parent") { type = NavType.StringType },
                navArgument("doc") { type = NavType.StringType },
                navArgument("title") { type = NavType.StringType; defaultValue = "Subagent" },
                navArgument("running") { type = NavType.BoolType; defaultValue = false },
            ),
        ) { entry ->
            val args = entry.arguments ?: return@composable
            SubagentScreen(
                model,
                parentId = args.getString("parent") ?: return@composable,
                docId = args.getString("doc") ?: return@composable,
                title = args.getString("title") ?: "Subagent",
                running = args.getBoolean("running"),
                onBack = { nav.popBackStack() },
                onOpenSubagent = { parent, doc, title, running -> nav.navigate(Routes.subagent(parent, doc, title, running)) },
            )
        }
        composable(Routes.VOICE) {
            codes.wavex.android.voice.VoiceStageScreen(
                model.voice,
                onClose = { nav.popBackStack() },
                onOpenChat = { chatId ->
                    nav.popBackStack()
                    open(chatId)
                },
                wallpaper = model.wallpaper,
            )
        }
        composable(Routes.NEW) {
            NewSessionScreen(
                model,
                onClose = { nav.popBackStack() },
                onCreated = { id ->
                    nav.popBackStack()
                    open(id)
                },
                onOpenBilling = { nav.navigate(Routes.BILLING) },
            )
        }
        composable(Routes.SEARCH) {
            SearchScreen(model, onBack = { nav.popBackStack() }, onOpen = { id ->
                if (wide) nav.popBackStack()
                open(id)
            })
        }
        composable(Routes.WELCOME, arguments = listOf(navArgument("step") { type = NavType.StringType; nullable = true })) { entry ->
            OnboardingScreen(model, entry.arguments?.getString("step")) { startSession ->
                nav.popBackStack()
                if (startSession) {
                    if (wide) shell.newSession() else nav.navigate(Routes.NEW)
                }
            }
        }
    }
    shell.settings?.let { start ->
        SettingsDialog(model, start, onDismiss = { shell.settings = null }, openChat = { id ->
            shell.settings = null
            open(id)
        })
    }
    Toasts(model, nav)
    }
    }
}

private val TERMINAL_DEMO = listOf("git log --oneline -5", "cargo test -p wavex-veil")

private fun androidx.navigation.NavGraphBuilder.settingsGraph(
    nav: NavHostController,
    model: AppModel,
    openChat: (String) -> Unit,
    onClose: (() -> Unit)? = null,
    openAgentChat: (String) -> Unit = openChat,
) {
    fun back() {
        if (!nav.popBackStack()) onClose?.invoke()
    }
    composable(Routes.AGENTS) {
        AgentsScreen(
            model,
            onBack = ::back,
            onOpenAgent = { id -> nav.navigate(Routes.agent(id)) },
            onOpenRequest = { id -> nav.navigate(Routes.request(id)) },
            onOpenChat = openAgentChat,
            onOpenTeamAgent = { org, agent -> nav.navigate(Routes.teamAgent(org, agent)) },
            onNewAgent = { nav.navigate(Routes.AGENT_NEW) },
            onOpenGroups = { nav.navigate(Routes.AGENT_GROUPS) },
        )
    }
    composable(Routes.AGENT_NEW) {
        // Once made, the agent's own page takes the editor's place.
        AgentEditorScreen(model, null, onBack = ::back, onOpenIntegrations = { nav.navigate(Routes.INTEGRATIONS) }, onSaved = { id ->
            nav.navigate(Routes.agent(id)) { popUpTo(Routes.AGENT_NEW) { inclusive = true } }
        })
    }
    composable(Routes.AGENT_EDIT, arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
        val id = entry.arguments?.getString("id") ?: return@composable
        AgentEditorScreen(model, id, onBack = ::back, onOpenIntegrations = { nav.navigate(Routes.INTEGRATIONS) }, onSaved = { back() })
    }
    composable(Routes.AGENT_GROUPS) {
        AgentGroupsScreen(model, onBack = ::back)
    }
    composable(
        Routes.TEAM_AGENT,
        arguments = listOf(navArgument("org") { type = NavType.StringType }, navArgument("agent") { type = NavType.StringType }),
    ) { entry ->
        val org = entry.arguments?.getString("org") ?: return@composable
        val agent = entry.arguments?.getString("agent") ?: return@composable
        TeamAgentScreen(model, org, agent, onBack = ::back, onOpenChat = openAgentChat)
    }
    composable(Routes.AGENT, arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
        val id = entry.arguments?.getString("id") ?: return@composable
        AgentScreen(
            model, id,
            onBack = ::back,
            onOpenChat = openAgentChat,
            onOpenVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
            onEdit = { nav.navigate(Routes.agentEdit(id)) },
        )
    }
    composable(Routes.REQUEST, arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
        val id = entry.arguments?.getString("id") ?: return@composable
        RequestScreen(model, id, onBack = ::back, onOpenChat = openAgentChat)
    }
    composable(Routes.SETTINGS) {
        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
            SettingsScreen(
                model,
                onArchived = { nav.navigate(Routes.ARCHIVED) },
                onOpenVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                onBack = ::back,
                onOpenProviders = { nav.navigate(Routes.providers(null)) },
                onOpenCloud = { nav.navigate(Routes.CLOUD) },
                onOpenBilling = { nav.navigate(Routes.BILLING) },
                onOpenIntegrations = { nav.navigate(Routes.INTEGRATIONS) },
            )
        }
    }
    composable(Routes.INTEGRATIONS) {
        IntegrationsScreen(model, onBack = ::back)
    }
    composable(Routes.ARCHIVED) {
        ArchivedScreen(model, onBack = ::back, onOpen = openChat)
    }
    composable(Routes.VOICE_SETTINGS) {
        codes.wavex.android.voice.VoiceSettingsScreen(model.voice, onBack = ::back)
    }
    composable(Routes.PROVIDERS, arguments = listOf(navArgument("target") { type = NavType.StringType; nullable = true })) { entry ->
        ProvidersScreen(
            model,
            entry.arguments?.getString("target"),
            onBack = ::back,
            onOpenAccounts = { target -> nav.navigate(Routes.accounts(target.encode(), signIn = false)) },
            onOpenCloud = { nav.navigate(Routes.CLOUD) },
        )
    }
    composable(Routes.CLOUD) {
        CloudSettingsScreen(
            model,
            onBack = ::back,
            onOpenBilling = { nav.navigate(Routes.BILLING) },
            onOpenAccounts = { target -> nav.navigate(Routes.accounts(target.encode(), signIn = false)) },
            onOpenRepoPicker = { nav.navigate(Routes.CLOUD_REPOS) },
        )
    }
    composable(Routes.BILLING) {
        BillingScreen(model, onBack = ::back)
    }
    composable(Routes.CLOUD_REPOS) {
        CloudRepoPickerScreen(model, onBack = ::back, onCreated = { back() })
    }
    composable(
        Routes.ACCOUNTS,
        arguments = listOf(navArgument("target") { type = NavType.StringType }, navArgument("signin") { type = NavType.BoolType; defaultValue = false }),
    ) { entry ->
        val target = entry.arguments?.getString("target")?.let { AccountsTarget.decode(it, model::deviceName) } ?: return@composable
        AgentAccountsScreen(model, target, signIn = entry.arguments?.getBoolean("signin") == true, onBack = ::back)
    }
}

@Composable
private fun SettingsDialog(model: AppModel, start: String, onDismiss: () -> Unit, openChat: (String) -> Unit) {
    androidx.compose.ui.window.Dialog(
        onDismissRequest = onDismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val nav = rememberNavController()
        Surface(
            shape = androidx.compose.foundation.shape.RoundedCornerShape(28.dp),
            color = MaterialTheme.colorScheme.background,
            modifier = Modifier.fillMaxWidth(0.9f).widthIn(max = 720.dp).fillMaxHeight(0.92f),
        ) {
            NavHost(nav, startDestination = start) {
                settingsGraph(nav, model, openChat = openChat, onClose = onDismiss)
            }
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.BoxScope.Toasts(model: AppModel, nav: NavHostController) {
    val host = remember { SnackbarHostState() }
    LaunchedEffect(Unit) {
        model.toasts.collect { toast ->
            host.currentSnackbarData?.dismiss()
            launch {
                val result = host.showSnackbar(toast.message, actionLabel = toast.action, withDismissAction = toast.action != null, duration = SnackbarDuration.Long)
                if (result == SnackbarResult.ActionPerformed) toast.run?.invoke()
            }
        }
    }
    val entry by nav.currentBackStackEntryAsState()
    val inset = when (entry?.destination?.route) {
        Routes.HOME -> 96.dp
        Routes.CHAT, Routes.NEW -> 96.dp
        Routes.TERMINAL, Routes.SUBAGENT -> 72.dp
        Routes.WELCOME -> 120.dp
        else -> 16.dp
    }
    SnackbarHost(host, Modifier.align(Alignment.BottomCenter).imePadding().navigationBarsPadding().padding(bottom = inset))
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class, androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun Home(
    model: AppModel,
    open: (String) -> Unit,
    selected: String? = null,
    onSettings: () -> Unit,
    onAgents: () -> Unit,
    onSearch: () -> Unit,
    onNew: () -> Unit,
    onArchived: () -> Unit,
    onVoice: () -> Unit,
    onVoiceSettings: () -> Unit,
    /** On a phone, Agents and Voice live in the tab bar instead of the search bar. */
    inTabs: Boolean = false,
) {
    var fabExpanded by rememberSaveable { mutableStateOf(true) }
    val fabScroll = remember {
        object : androidx.compose.ui.input.nestedscroll.NestedScrollConnection {
            override fun onPreScroll(available: androidx.compose.ui.geometry.Offset, source: androidx.compose.ui.input.nestedscroll.NestedScrollSource): androidx.compose.ui.geometry.Offset {
                if (available.y < -4f) fabExpanded = false else if (available.y > 4f) fabExpanded = true
                return androidx.compose.ui.geometry.Offset.Zero
            }
        }
    }
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        Box(Modifier.fillMaxSize().nestedScroll(fabScroll)) {
            SessionsScreen(
                model,
                onOpen = open,
                onArchived = onArchived,
                selected = selected,
                onSearch = onSearch,
                onSettings = onSettings,
                searchActions = {
                    if (!inTabs) AgentsHeaderButton(model, onAgents)
                    if (!inTabs && codes.wavex.android.voice.rememberVoiceVisible(model.voice)) {
                        codes.wavex.android.voice.VoiceHeaderButton(
                            model.voice,
                            onOpenStage = onVoice,
                            onOpenSettings = onVoiceSettings,
                            size = 40.dp,
                            container = Color.Transparent,
                        )
                    }
                },
            )
        }
        ExtendedFloatingActionButton(
            text = { Text("New session") },
            icon = { ZIcon(ZIcons.NewSession, null, Modifier.size(24.dp)) },
            onClick = onNew,
            expanded = fabExpanded,
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .navigationBarsPadding()
                .padding(16.dp),
        )
    }
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun Tip(text: String, content: @Composable () -> Unit) {
    TooltipBox(
        positionProvider = TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Above),
        tooltip = { PlainTooltip { Text(text) } },
        state = rememberTooltipState(),
        content = content,
    )
}
