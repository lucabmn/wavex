package codes.wavex.android.core

internal fun launchOptions(
    debuggable: Boolean,
    demo: Boolean,
    flag: (String) -> Boolean,
    text: (String) -> String?,
): LaunchOptions {
    if (!debuggable) {
        return if (demo) LaunchOptions(demo = true, route = text("route")) else LaunchOptions()
    }

    val route = text("route")
    val reset = flag("signedout")
    // A route without an account opens the demo. No need to erase an account to get there.
    val offline = demo || reset && route != null
    return LaunchOptions(
        demo = offline,
        fast = flag("fast"),
        longReply = flag("longreply"),
        big = flag("big"),
        huge = flag("huge"),
        noProjects = flag("noprojects"),
        signedOut = reset && !offline,
        route = route,
        companion = text("companion"),
        terminalDemo = flag("terminal-demo"),
        cloud = flag("cloud"),
        wallpaper = text("wallpaper"),
        wallpaperEffect = text("wallpaper-effect"),
        voicePreview = flag("voice-preview"),
        voiceStage = flag("voice-stage"),
        remoteVoice = flag("remote-voice"),
        voiceSelfTest = flag("voice-selftest"),
        noRelayLayer = flag("no-relay-layer"),
        sendOnOpen = text("send-on-open"),
    )
}
