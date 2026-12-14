package codes.wavex.android.voice

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import codes.wavex.android.R
import uniffi.wavex_core.AgentView
import uniffi.wavex_core.AgentsView
import uniffi.wavex_core.CoreClient
import uniffi.wavex_core.DeviceView
import uniffi.wavex_core.VoiceAnswer
import uniffi.wavex_core.VoiceCall
import uniffi.wavex_core.VoiceCallEnd
import uniffi.wavex_core.VoiceCallListener
import uniffi.wavex_core.VoiceCallPhase
import uniffi.wavex_core.VoiceCallState
import uniffi.wavex_core.VoiceCallTarget
import uniffi.wavex_core.VoiceCallWork
import uniffi.wavex_core.VoiceOrb
import uniffi.wavex_core.VoiceSpeaker
import uniffi.wavex_core.WorkspaceSnapshot
import uniffi.wavex_core.defaultVoiceStyles
import uniffi.wavex_core.voiceHostCapability
import uniffi.wavex_core.voiceTargetCapability
import uniffi.wavex_core.voiceUpdateHostHint
import java.lang.ref.WeakReference
import java.util.Locale
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sin

/** A named call may have used a different computer from the default. */
internal class VoiceRetry(owner: Any, private val host: String, val agent: String?) {
    private val owner = WeakReference(owner)

    fun matches(owner: Any?, host: String, takesTargets: Boolean): Boolean =
        owner != null && this.owner.get() === owner && this.host == host && (agent == null || takesTargets)
}

enum class VoiceRoute { Speaker, Earpiece, External }

data class VoiceSnapshot(
    val live: Boolean = false,
    val state: VoiceCallState? = null,
    val endReason: VoiceCallEnd? = null,
    val muted: Boolean = false,
    val hostName: String = "",
    /** The agent on the line, or about to be; nobody is the voice session. */
    val callee: AgentView? = null,
    val activeSince: Long? = null,
    val activeSinceWall: Long? = null,
    val styles: List<String> = emptyList(),
    val speakerOn: Boolean = true,
    val route: VoiceRoute = VoiceRoute.Speaker,
    val previewing: Boolean = false,
) {
    val active: Boolean get() = state?.phase == VoiceCallPhase.ACTIVE
    val orb: VoiceOrb get() = state?.orb ?: if (live) VoiceOrb.CONNECTING else VoiceOrb.IDLE
    val awaitingInput: Boolean get() = state?.work == VoiceCallWork.AWAITING_INPUT
    val chatId: String? get() = state?.chatId
    val calleeName: String get() = callee?.name ?: "Codex"

    fun elapsedText(now: Long = SystemClock.elapsedRealtime()): String? {
        val since = activeSince ?: return null
        val seconds = max(0L, (now - since) / 1000)
        val h = seconds / 3600
        val m = seconds / 60 % 60
        val s = seconds % 60
        return if (h > 0) String.format(Locale.US, "%d:%02d:%02d", h, m, s) else String.format(Locale.US, "%d:%02d", m, s)
    }

    val statusText: String
        get() {
            val state = state ?: return if (live) "Calling ${callee?.name ?: hostName}…" else "Codex voice"
            if (state.phase == VoiceCallPhase.CONNECTING) return "Connecting to $hostName…"
            if (state.phase == VoiceCallPhase.ENDING) return "Ending…"
            return when (state.orb) {
                VoiceOrb.SPEAKING -> "Speaking"
                VoiceOrb.AWAITING_INPUT -> "$calleeName needs your answer"
                VoiceOrb.WORKING -> "Working on it…"
                VoiceOrb.MUTED -> "Muted"
                else -> "Listening"
            }
        }

    fun message(reason: VoiceCallEnd): String =
        VoiceController.message(reason, hostName.ifEmpty { "the selected device" }, callee?.name)
}

data class VoiceNotice(val reason: VoiceCallEnd, val message: String) {
    val action: String? get() = VoiceController.remedy(reason)
}

/** Where a call to an agent would go, or why it can't be placed yet. */
sealed interface AgentLine {
    data class Host(val device: DeviceView) : AgentLine
    data class Choose(val hosts: List<DeviceView>) : AgentLine
    data class Blocked(val why: String) : AgentLine
}

class VoiceController(
    context: Context,
    private val client: StateFlow<CoreClient?>,
    workspace: StateFlow<WorkspaceSnapshot?>,
    private val agents: StateFlow<AgentsView?>,
) {
    companion object {
        private const val TAG = "WavexVoice"
        val capability: String by lazy { voiceHostCapability() }
        val targetCapability: String by lazy { voiceTargetCapability() }

        /**
         * How often a call that takes over another's line asks again while
         * the host still holds it for the one just hung up, as the desktop does.
         */
        private const val REDIAL_TRIES = 8
        private const val REDIAL_WAIT_MS = 400L

        const val ACTION_OPEN_STAGE = "codes.wavex.android.voice.OPEN_STAGE"

        @Volatile
        var current: WeakReference<VoiceController>? = null
            private set

        fun compatible(device: DeviceView): Boolean = device.isExecutionHost && capability in device.capabilities

        fun takesTargets(device: DeviceView): Boolean = targetCapability in device.capabilities

        fun opensStage(intent: Intent?): Boolean {
            intent ?: return false
            if (intent.action == ACTION_OPEN_STAGE) return true
            val data = intent.data ?: return false
            return data.scheme == "wavex" && data.host == "voice"
        }

        fun message(reason: VoiceCallEnd, host: String, callee: String? = null): String = when (reason) {
            VoiceCallEnd.MICROPHONE_DENIED -> "Wavex needs microphone access to talk with ${callee ?: "Codex"}."
            VoiceCallEnd.AUDIO_UNAVAILABLE -> "The audio connection closed. Start a new call to reconnect."
            VoiceCallEnd.RUNTIME_MISSING -> "Voice needs the audio helper of Codex's own installer on $host. Install or update Codex there, then try again."
            VoiceCallEnd.SIGN_IN_REQUIRED -> "Sign in to Codex with ChatGPT on $host."
            VoiceCallEnd.USAGE_UNAVAILABLE -> "Codex usage is currently unavailable on $host."
            VoiceCallEnd.BUSY -> "$host is already on a voice call."
            VoiceCallEnd.HOST_UNAVAILABLE -> "$host isn't reachable right now."
            VoiceCallEnd.HOST_INCOMPATIBLE -> "Update Wavex on $host and enable remote voice there."
            VoiceCallEnd.CONNECTION_LOST -> "The call dropped. Start a new one to reconnect."
            VoiceCallEnd.UPDATE_HOST -> "Calling an agent needs a newer Wavex on $host. ${voiceUpdateHostHint()}."
            VoiceCallEnd.CALLEE_UNAVAILABLE -> "${callee ?: "That agent"} can't be called right now."
            VoiceCallEnd.OTHER -> "The call ended unexpectedly. Start a new one to try again."
        }

        /**
         * What the person can do about a call that ended, if calling again
         * or a trip to Settings could help. Nothing here helps a device that
         * has to be updated first.
         */
        fun remedy(reason: VoiceCallEnd): String? = when (reason) {
            VoiceCallEnd.MICROPHONE_DENIED -> "Settings"
            VoiceCallEnd.UPDATE_HOST, VoiceCallEnd.HOST_INCOMPATIBLE, VoiceCallEnd.RUNTIME_MISSING -> null
            else -> "Retry"
        }

        /** What the voice entry says it does before any call runs. */
        fun entryTitle(callee: AgentView?): String = "Talk to ${callee?.name ?: "Codex"}"

        fun styleLabel(style: String?): String =
            style?.replaceFirstChar { it.titlecase(Locale.getDefault()) } ?: "Codex default"
    }

    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val scope = MainScope()
    private val prefs = this.context.getSharedPreferences("voice", 0)
    private val debuggable = this.context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
    private val sounds = CallSounds(this.context)

    private var call: VoiceCall? = null
    private var media: VoiceMedia? = null
    private var device: DeviceView? = null
    private var retry: VoiceRetry? = null
    private val target: String? get() = retry?.agent
    private var answer: VoiceAnswer? = null
    private var redials = 0
    private var redial: Runnable? = null
    private var generation = 0L
    private var stageViews = 0
    private var proximity: Proximity? = null

    var forced: Boolean = false
        set(value) {
            field = value
            _forcedFlow.value = value
        }
    private val _forcedFlow = MutableStateFlow(false)

    private val _snapshot = MutableStateFlow(VoiceSnapshot(styles = runCatching { defaultVoiceStyles() }.getOrDefault(emptyList())))
    val snapshot: StateFlow<VoiceSnapshot> = _snapshot.asStateFlow()
    val live: Boolean get() = _snapshot.value.live

    val devices: StateFlow<List<DeviceView>> = workspace
        .map { it?.devices.orEmpty() }
        .stateIn(scope, SharingStarted.Eagerly, workspace.value?.devices.orEmpty())

    private val _selectedHost = MutableStateFlow<String?>(null)
    val selectedHost: StateFlow<String?> = _selectedHost.asStateFlow()
    private val _selectedStyle = MutableStateFlow<String?>(null)
    val selectedStyle: StateFlow<String?> = _selectedStyle.asStateFlow()

    private val _notice = MutableStateFlow<VoiceNotice?>(null)
    val notice: StateFlow<VoiceNotice?> = _notice.asStateFlow()

    private val _stageRequests = Channel<Unit>(Channel.CONFLATED)
    val stageRequests: Flow<Unit> = _stageRequests.receiveAsFlow()

    private val _permissionRequest = MutableStateFlow<CompletableDeferred<Boolean>?>(null)
    val permissionRequest: StateFlow<CompletableDeferred<Boolean>?> = _permissionRequest.asStateFlow()

    /**
     * Who answers a call that names nobody: the chief where there is one and
     * the voice device knows agents, else the voice session.
     */
    val defaultCallee: StateFlow<AgentView?> = combine(agents, devices, _selectedHost) { _, _, _ -> chiefOn(startHost()) }
        .stateIn(scope, SharingStarted.Eagerly, null)

    init {
        current = WeakReference(this)
        scope.launch { client.collect { loadPreferences() } }
    }

    private fun chiefOn(host: DeviceView?): AgentView? {
        val view = agents.value ?: return null
        val id = view.chiefId ?: return null
        if (host != null && !takesTargets(host)) return null
        return view.agents.firstOrNull { it.id == id }
    }

    private fun agent(id: String): AgentView? =
        agents.value?.let { view -> (view.agents + view.archived).firstOrNull { it.id == id } }
            ?: runCatching { client.value?.agent(id) }.getOrNull()

    fun line(agent: AgentView): AgentLine {
        val on = device
        if (live && on != null) {
            return if (takesTargets(on)) AgentLine.Host(on) else AgentLine.Blocked(message(VoiceCallEnd.UPDATE_HOST, on.name))
        }
        val hosts = hosts()
        if (hosts.isEmpty()) {
            return AgentLine.Blocked(
                if (available) {
                    "Your voice device is offline. You can call ${agent.name} once it is back."
                } else {
                    "No device can host voice yet. Start Wavex with remote voice enabled on your Mac or server."
                },
            )
        }
        val ready = hosts.filter(::takesTargets)
        val chosen = startHost()
        if (ready.isEmpty()) return AgentLine.Blocked(message(VoiceCallEnd.UPDATE_HOST, (chosen ?: hosts.first()).name))
        if (chosen != null && takesTargets(chosen)) return AgentLine.Host(chosen)
        return ready.singleOrNull()?.let { AgentLine.Host(it) } ?: AgentLine.Choose(ready)
    }

    private fun allDevices(): List<DeviceView> =
        runCatching { client.value?.devices() }.getOrNull() ?: devices.value

    fun hosts(): List<DeviceView> = allDevices().filter { it.online && callable(it) }

    fun callable(device: DeviceView): Boolean = compatible(device) || (forced && device.isExecutionHost)

    val available: Boolean get() = forced || _snapshot.value.previewing || allDevices().any(::compatible)

    fun availableAmong(devices: List<DeviceView>): Boolean = forced || _snapshot.value.previewing || devices.any(::compatible)

    fun startHost(): DeviceView? {
        val hosts = hosts()
        _selectedHost.value?.let { id -> hosts.firstOrNull { it.id == id }?.let { return it } }
        return hosts.singleOrNull()
    }

    private val preferenceKey: String
        get() {
            val c = client.value
            val user = runCatching { c?.userId() }.getOrNull() ?: "none"
            val org = runCatching { c?.orgId() }.getOrNull() ?: "none"
            return "remoteVoice.$user.$org"
        }

    private fun loadPreferences() {
        val key = preferenceKey
        _selectedHost.value = prefs.getString("$key.host", null)
        _selectedStyle.value = prefs.getString("$key.style", null)
    }

    fun selectHost(id: String?) {
        if (live) return
        prefs.edit().putString("$preferenceKey.host", id).apply()
        _selectedHost.value = id
    }

    fun selectStyle(style: String?) {
        prefs.edit().putString("$preferenceKey.style", style).apply()
        _selectedStyle.value = style
    }

    fun open(): Boolean = live || start()

    /**
     * Places a call, to [agent] or to whoever answers by default. There is
     * one call at a time: asking for someone else while one runs hangs up and
     * dials again, and asking for who is already on the line keeps it.
     */
    fun start(host: DeviceView? = null, agent: String? = null): Boolean {
        val switching = live
        if (switching && (agent == null || agent == target || agent == answer?.agentId)) return true
        val client = client.value ?: return false
        val device = host ?: (if (switching) this.device else null) ?: startHost() ?: return false
        if (switching) release()
        if (host != null && agent == null) selectHost(device.id)
        retry = VoiceRetry(client, device.id, agent)
        redials = if (switching) REDIAL_TRIES else 0
        if (!dial(client, device)) {
            if (switching) finish(VoiceCallEnd.HOST_UNAVAILABLE)
            return false
        }
        haptic(VibrationEffect.EFFECT_CLICK)
        if (!switching) sounds.play(CallSounds.Sound.Start)
        return true
    }

    /** Calls whoever the last call was for again. */
    fun startAgain(): Boolean {
        if (live) return true
        val retry = retry ?: return false
        val host = hosts().firstOrNull { retry.matches(client.value, it.id, takesTargets(it)) } ?: return false
        return start(host, retry.agent)
    }

    private fun dial(client: CoreClient, device: DeviceView): Boolean {
        generation++
        val generation = generation
        _notice.value = null
        val previous = _snapshot.value
        val media = VoiceMedia(context, this, speakerOn = previous.speakerOn)
        media.onFailure = { if (this.generation == generation) finish(VoiceCallEnd.AUDIO_UNAVAILABLE) }
        media.onRoute = { route -> if (this.generation == generation) _snapshot.update { it.copy(route = route) } }
        val call = try {
            client.startVoiceCall(device.id, target?.let { VoiceCallTarget.Agent(it) }, _selectedStyle.value, media, Bridge(this, generation))
        } catch (e: Exception) {
            Log.w(TAG, "startVoiceCall failed", e)
            media.close()
            return false
        }
        media.attach(call)
        this.call = call
        this.media = media
        this.device = device
        answer = null
        _snapshot.value = VoiceSnapshot(
            live = true,
            hostName = device.name,
            callee = target?.let(::agent) ?: if (target == null) chiefOn(device) else null,
            styles = previous.styles,
            speakerOn = previous.speakerOn,
            route = if (previous.speakerOn) VoiceRoute.Speaker else VoiceRoute.Earpiece,
        )
        return true
    }

    /** Lets go of the line without ending what the person sees as the call. */
    private fun release() {
        stopPreview()
        generation++
        redial?.let(main::removeCallbacks)
        redial = null
        media?.close()
        call?.let { c ->
            runCatching { c.stop() }
            runCatching { c.close() }
        }
        call = null
        media = null
        answer = null
        setProximityMonitoring(false)
    }

    fun toggleMute() {
        val s = _snapshot.value
        if (!s.live) return
        val muted = !s.muted
        media?.muteLocally(muted)
        call?.let { c -> runCatching { c.setMuted(muted) } }
        _snapshot.update { it.copy(muted = muted, state = if (it.previewing) it.state?.copy(muted = muted) else it.state) }
        VoiceCallService.refresh(context)
    }

    fun toggleSpeaker() {
        val on = !_snapshot.value.speakerOn
        media?.setSpeaker(on)
        _snapshot.update {
            it.copy(speakerOn = on, route = if (it.route == VoiceRoute.External && media != null) it.route else if (on) VoiceRoute.Speaker else VoiceRoute.Earpiece)
        }
    }

    fun stop() {
        if (!live) return
        haptic(VibrationEffect.EFFECT_HEAVY_CLICK)
        finish(null)
    }

    fun signOut() {
        stop()
        retry = null
        _notice.value = null
        completePermission(false)
        _stageRequests.tryReceive()
        _snapshot.value = VoiceSnapshot(styles = runCatching { defaultVoiceStyles() }.getOrDefault(emptyList()))
    }

    fun dismissEndReason() {
        if (_snapshot.value.endReason == null) return
        _snapshot.update { it.copy(endReason = null) }
    }

    fun dismissNotice() {
        _notice.value = null
    }

    fun noticeAction(openSettings: () -> Unit) {
        val notice = _notice.value ?: return
        _notice.value = null
        if (notice.reason == VoiceCallEnd.MICROPHONE_DENIED) openSettings() else if (startAgain()) requestStage()
    }

    fun requestStage() {
        _stageRequests.trySend(Unit)
    }

    internal fun stageShown(shown: Boolean) {
        stageViews = max(0, stageViews + if (shown) 1 else -1)
        val notice = _notice.value
        if (shown && notice != null && !live) {
            _notice.value = null
            _snapshot.update { it.copy(endReason = notice.reason) }
        }
    }

    private fun finish(reason: VoiceCallEnd?) {
        val s = _snapshot.value
        val sounds = (call != null || redial != null) && (s.activeSince != null || reason == null)
        release()
        if (sounds) this.sounds.play(CallSounds.Sound.End)
        redials = 0
        device = null
        VoiceCallService.stop(context)
        var shown = reason
        if (reason != null) {
            haptic(VibrationEffect.EFFECT_DOUBLE_CLICK)
            if (stageViews == 0) {
                _notice.value = VoiceNotice(reason, s.message(reason))
                shown = null
            }
        }
        _snapshot.update {
            it.copy(live = false, state = null, activeSince = null, activeSinceWall = null, endReason = shown, previewing = false)
        }
    }

    internal fun receive(state: VoiceCallState, generation: Long) {
        if (generation != this.generation || !live) return
        val s = _snapshot.value
        val becameActive = state.phase == VoiceCallPhase.ACTIVE && s.state?.phase != VoiceCallPhase.ACTIVE
        _snapshot.update {
            it.copy(
                state = state,
                styles = state.voices.ifEmpty { it.styles },
                activeSince = if (becameActive) SystemClock.elapsedRealtime() else it.activeSince,
                activeSinceWall = if (becameActive) System.currentTimeMillis() else it.activeSinceWall,
            )
        }
        if (becameActive) {
            setProximityMonitoring(true)
            haptic(VibrationEffect.EFFECT_TICK)
        }
        VoiceCallService.refresh(context)
    }

    internal fun answered(answer: VoiceAnswer, generation: Long) {
        if (generation != this.generation || !live) return
        this.answer = answer
        _snapshot.update { it.copy(callee = answer.agentId?.let(::agent)) }
        VoiceCallService.refresh(context)
    }

    internal fun closed(reason: VoiceCallEnd?, generation: Long) {
        if (generation != this.generation || !live) return
        val client = client.value
        val device = device
        // The host has one line, and the call this one replaced may not have
        // let go of it yet.
        if (reason == VoiceCallEnd.BUSY && redials > 0 && client != null && device != null) {
            redials--
            release()
            _snapshot.update { it.copy(state = null, activeSince = null, activeSinceWall = null) }
            val again = Runnable {
                redial = null
                if (!dial(client, device)) finish(VoiceCallEnd.HOST_UNAVAILABLE)
            }
            redial = again
            main.postDelayed(again, REDIAL_WAIT_MS)
            return
        }
        finish(reason)
    }

    fun hasMicrophone(): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    internal suspend fun requestMicrophone(): Boolean {
        if (hasMicrophone()) return true
        val request = CompletableDeferred<Boolean>()
        _permissionRequest.value?.complete(false)
        _permissionRequest.value = request
        val granted = withTimeoutOrNull(28_000) { request.await() } ?: false
        if (_permissionRequest.value === request) _permissionRequest.value = null
        return granted && hasMicrophone()
    }

    internal fun completePermission(granted: Boolean) {
        _permissionRequest.value?.complete(granted)
        _permissionRequest.value = null
    }

    private fun setProximityMonitoring(on: Boolean) {
        if (on && proximity == null && !_snapshot.value.previewing) {
            proximity = Proximity(context) { near -> media?.setNearEar(near) }.also { it.start() }
        } else if (!on) {
            proximity?.stop()
            proximity = null
        }
    }

    private fun haptic(effect: Int) {
        runCatching {
            val vibrator = if (Build.VERSION.SDK_INT >= 31) {
                context.getSystemService(VibratorManager::class.java)?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                context.getSystemService(Vibrator::class.java)
            }
            vibrator?.vibrate(VibrationEffect.createPredefined(effect))
        }
    }

    private var previewTick: Runnable? = null

    fun preview(): Boolean {
        if (!debuggable || live) return false
        val script = listOf(
            PreviewTurn(VoiceOrb.LISTENING, VoiceCallWork.IDLE, "Open a chat on the Mac and ask Claude to fix the failing sync test", VoiceSpeaker.USER),
            PreviewTurn(VoiceOrb.SPEAKING, VoiceCallWork.IDLE, "On it. I'm starting a Claude session in the comet project to look at the sync test.", null),
            PreviewTurn(VoiceOrb.WORKING, VoiceCallWork.WORKING, "On it. I'm starting a Claude session in the comet project to look at the sync test.", VoiceSpeaker.ASSISTANT),
            PreviewTurn(VoiceOrb.AWAITING_INPUT, VoiceCallWork.AWAITING_INPUT, "Claude wants to know whether to update the fixture or the parser.", VoiceSpeaker.ASSISTANT),
        )
        generation++
        _notice.value = null
        _snapshot.update {
            it.copy(
                live = true,
                previewing = true,
                hostName = "Fedora",
                callee = chiefOn(null),
                endReason = null,
                muted = false,
                activeSince = SystemClock.elapsedRealtime() - 83_000,
                activeSinceWall = System.currentTimeMillis() - 83_000,
            )
        }
        var step = 0
        val tick = object : Runnable {
            override fun run() {
                val turn = (step / 40) % script.size
                val t = script[turn]
                val wave = abs(sin(step / 2.3)).toFloat()
                val words = t.caption.split(" ")
                val streamed = words.take(1 + (step % 40) / 3).joinToString(" ")
                val muted = _snapshot.value.muted
                val state = VoiceCallState(
                    phase = VoiceCallPhase.ACTIVE,
                    orb = if (muted && t.orb == VoiceOrb.LISTENING) VoiceOrb.MUTED else t.orb,
                    chatId = "voice-orchestrator-preview",
                    work = t.work,
                    muted = muted,
                    speaking = t.orb == VoiceOrb.SPEAKING,
                    caption = streamed,
                    captionSpeaker = t.speaker,
                    captionItem = "preview-$turn",
                    microphone = if (t.orb == VoiceOrb.LISTENING && !muted) wave else 0f,
                    speaker = if (t.orb == VoiceOrb.SPEAKING) wave else 0f,
                    voices = emptyList(),
                )
                _snapshot.update { it.copy(state = state) }
                step++
                main.postDelayed(this, 100)
            }
        }
        previewTick = tick
        tick.run()
        if (hasMicrophone()) VoiceCallService.start(context)
        return true
    }

    fun selfTest() {
        if (!debuggable || live) return
        scope.launch {
            val peer = VoicePeer(context, this@VoiceController, speakerOn = true)
            val started = SystemClock.elapsedRealtime()
            val result = try {
                peer.prepare()
                Log.i(TAG, "self-test: prepared (factory, peer connection, audio track, data channel)")
                val sdp = peer.offer()
                "ok: offer ${sdp.length} bytes in ${SystemClock.elapsedRealtime() - started} ms, " +
                    "audio=${"m=audio" in sdp}, datachannel=${"webrtc-datachannel" in sdp}, " +
                    "candidates=${sdp.lines().count { it.startsWith("a=candidate") }}"
            } catch (e: Exception) {
                "failed: $e"
            } finally {
                peer.close()
                VoiceCallService.stop(context)
            }
            Log.i(TAG, "self-test $result")
        }
    }

    private fun stopPreview() {
        previewTick?.let(main::removeCallbacks)
        previewTick = null
    }

    private data class PreviewTurn(val orb: VoiceOrb, val work: VoiceCallWork, val caption: String, val speaker: VoiceSpeaker?)

    private class Bridge(controller: VoiceController, private val generation: Long) : VoiceCallListener {
        private val controller = WeakReference(controller)
        private val main = Handler(Looper.getMainLooper())
        override fun onVoiceState(state: VoiceCallState) {
            main.post { controller.get()?.receive(state, generation) }
        }

        override fun onVoiceAnswered(answer: VoiceAnswer) {
            main.post { controller.get()?.answered(answer, generation) }
        }

        override fun onVoiceClosed(reason: VoiceCallEnd?) {
            main.post { controller.get()?.closed(reason, generation) }
        }
    }
}

internal class CallSounds(private val context: Context) {
    enum class Sound { Start, End }

    private val pool = SoundPool.Builder()
        .setMaxStreams(2)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION_SIGNALLING)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build(),
        )
        .build()
    private val ids = mapOf(
        Sound.Start to pool.load(context, R.raw.voice_start, 1),
        Sound.End to pool.load(context, R.raw.voice_end, 1),
    )
    private val loaded = mutableSetOf<Int>()
    private var pending: Int? = null

    init {
        pool.setOnLoadCompleteListener { _, id, status ->
            if (status != 0) return@setOnLoadCompleteListener
            loaded += id
            if (pending == id) {
                pending = null
                pool.play(id, 1f, 1f, 1, 0, 1f)
            }
        }
    }

    fun play(sound: Sound) {
        val audio = context.getSystemService(AudioManager::class.java)
        if (audio != null && audio.ringerMode != AudioManager.RINGER_MODE_NORMAL) return
        val id = ids[sound] ?: return
        if (id in loaded) pool.play(id, 1f, 1f, 1, 0, 1f) else pending = id
    }
}

private class Proximity(context: Context, private val onChange: (Boolean) -> Unit) : SensorEventListener {
    private val sensors = context.getSystemService(SensorManager::class.java)
    private val sensor = sensors?.getDefaultSensor(Sensor.TYPE_PROXIMITY)
    private val lock: PowerManager.WakeLock? = context.getSystemService(PowerManager::class.java)?.let { power ->
        if (power.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK)) {
            power.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "wavex:voice-proximity")
        } else {
            null
        }
    }
    private var near = false

    fun start() {
        sensor?.let { sensors?.registerListener(this, it, SensorManager.SENSOR_DELAY_NORMAL) }
        runCatching { if (lock?.isHeld == false) lock.acquire(4 * 60 * 60 * 1000L) }
    }

    fun stop() {
        sensors?.unregisterListener(this)
        runCatching { if (lock?.isHeld == true) lock.release(PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY) }
        if (near) onChange(false)
        near = false
    }

    override fun onSensorChanged(event: SensorEvent) {
        val range = sensor?.maximumRange ?: return
        val value = event.values.firstOrNull() ?: return
        val now = value < range && value < 5f
        if (now != near) {
            near = now
            onChange(now)
        }
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
}
