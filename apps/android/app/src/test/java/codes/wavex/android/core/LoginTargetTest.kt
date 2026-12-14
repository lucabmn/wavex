package codes.wavex.android.core

import codes.wavex.android.BuildConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class LoginTargetTest {
    private val regular = "codes.wavex.android"
    private val isolated = "$regular.test9169c04fdef29a27ada33d075af7798ce50b723a5c3d356eb9ffaa96e24cab7c"
    private val production = "https://edge.wavex.codes"
    private val edge = "https://lab.example.test"
    private val client = "client_01J00000000000000000000000"
    private val original = "client_01M98DYBTJS1G1N5WB38JH09V7"
    private val url = "https://api.workos.com/user_management/authorize?response_type=code&client_id=$original" +
        "&redirect_uri=wavex%3A%2F%2Fcallback&provider=authkit&state=s%20t%261%2B$original"

    @Test
    fun generatedPackageAndLoginSettingsAgree() {
        val target = LoginTarget.forBuild(
            BuildConfig.DEBUG, BuildConfig.APPLICATION_ID,
            BuildConfig.TEST_EDGE, BuildConfig.TEST_WORKOS_CLIENT, production,
        )
        val configured = BuildConfig.DEBUG && BuildConfig.APPLICATION_ID != regular
        assertEquals(if (configured) BuildConfig.TEST_EDGE else production, target.edgeUrl)
        assertEquals(if (configured) url.replaceFirst(original, BuildConfig.TEST_WORKOS_CLIENT) else url, target.authorizeUrl(url))
    }

    @Test
    fun unconfiguredBuildsKeepTheCoreDefaults() {
        for (debug in listOf(false, true)) {
            val target = LoginTarget.forBuild(debug, regular, "", "", production)
            assertEquals(production, target.edgeUrl)
            assertEquals(url, target.authorizeUrl(url))
        }
    }

    @Test
    fun debugChangesOnlyTheClientParameter() {
        val target = LoginTarget.forBuild(true, isolated, edge, client, production)
        assertEquals(edge, target.edgeUrl)
        assertEquals(url.replaceFirst(original, client), target.authorizeUrl(url))
    }

    @Test
    fun aDifferentPairCannotReuseTheInstalledProfile() {
        for ((origin, id) in listOf(
            "" to "", "" to client, edge to "", edge to original,
            production to client, "https://other.example.test" to client, edge to (client.dropLast(1) + "1"),
        )) {
            assertThrows(IllegalArgumentException::class.java) {
                LoginTarget.forBuild(true, isolated, origin, id, production)
            }
        }
    }

    @Test
    fun aTestPairRequiresDebugAndItsOwnPackage() {
        assertThrows(IllegalArgumentException::class.java) {
            LoginTarget.forBuild(false, isolated, edge, client, production)
        }
        assertThrows(IllegalArgumentException::class.java) {
            LoginTarget.forBuild(true, regular, edge, client, production)
        }
    }

    @Test
    fun anUnexpectedCoreUrlCannotOpenTheProductionLogin() {
        val target = LoginTarget.forBuild(true, isolated, edge, client, production)
        assertNull(target.authorizeUrl(url.replace("client_id", "other")))
        assertNull(target.authorizeUrl("$url&client_id=$original"))
        assertNull(target.authorizeUrl(url.replaceFirst(original, client)))
        assertNull(target.authorizeUrl(url.replace("api.workos.com", "other.example.test")))
    }
}
