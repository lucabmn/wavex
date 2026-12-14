package codes.wavex.android

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import codes.wavex.android.core.launchOptions
import codes.wavex.android.ui.WavexRoot

class MainActivity : ComponentActivity() {
    private val model get() = (application as WavexApplication).model

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val extras = intent.extras
        val debuggable = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        model.boot(
            launchOptions(
                debuggable = debuggable,
                demo = extras?.getBoolean("demo") == true,
                flag = { extras?.getBoolean(it) == true },
                text = { extras?.getString(it) },
            ),
        )
        handleCallback(intent)
        setContent { WavexRoot(model) }
    }

    private val fastestModeId by lazy { fastestDisplayModeId() }
    private val releaseFastestMode = Runnable { preferDisplayMode(0) }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                window.decorView.removeCallbacks(releaseFastestMode)
                preferDisplayMode(fastestModeId)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL ->
                window.decorView.postDelayed(releaseFastestMode, 10_000)
        }
        return super.dispatchTouchEvent(ev)
    }

    private fun preferDisplayMode(id: Int) {
        if (window.attributes.preferredDisplayModeId != id) {
            window.attributes = window.attributes.apply { preferredDisplayModeId = id }
        }
    }

    private fun fastestDisplayModeId(): Int {
        @Suppress("DEPRECATION")
        val display = (if (Build.VERSION.SDK_INT >= 30) display else windowManager.defaultDisplay) ?: return 0
        val current = display.mode
        return display.supportedModes
            .filter { it.physicalWidth == current.physicalWidth && it.physicalHeight == current.physicalHeight }
            .maxByOrNull { it.refreshRate }?.modeId ?: 0
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleCallback(intent)
    }

    private fun handleCallback(intent: Intent?) {
        if (codes.wavex.android.voice.VoiceController.opensStage(intent)) {
            if (model.voice.live) model.voice.requestStage()
            return
        }
        val data = intent?.data ?: return
        if (data.scheme != "wavex") return
        if (data.host == "callback") model.handleCallback(data.toString()) else model.browser.links.tryEmit(data)
    }

    override fun onResume() {
        super.onResume()
        model.browser.resumes.tryEmit(Unit)
    }
}
