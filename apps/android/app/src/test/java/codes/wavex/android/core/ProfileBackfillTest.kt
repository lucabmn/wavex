package codes.wavex.android.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.wavex_core.AuthTokens
import uniffi.wavex_core.Credentials

class ProfileBackfillTest {
    private data class Client(val demo: Boolean = false)

    private val client = Client()
    private val stored = Credentials.WorkOs("user-a", "org-a", AuthTokens("access", "refresh"))

    @Test
    fun acceptsCurrentResponseEvenAfterTokenRotation() {
        val rotated = Credentials.WorkOs("user-a", "org-a", AuthTokens("new-access", "new-refresh"))
        assertTrue(canBackfillProfile(client, client, stored, stored, null))
        assertTrue(canBackfillProfile(client, client, stored, rotated, null))
    }

    @Test
    fun rejectsLateResponseAfterSignOutSameAccountSignInOrDemo() {
        assertFalse(canBackfillProfile(client, null, stored, stored, null))
        assertFalse(canBackfillProfile(client, Client(), stored, stored, null))
        assertFalse(canBackfillProfile(client, Client(demo = true), stored, stored, null))
    }

    @Test
    fun rejectsMissingOrChangedAccountAndOrganization() {
        val otherUser = Credentials.WorkOs("user-b", "org-a", stored.tokens)
        val otherOrg = Credentials.WorkOs("user-a", "org-b", stored.tokens)
        assertFalse(canBackfillProfile(client, client, stored, null, null))
        assertFalse(canBackfillProfile(client, client, stored, Credentials.Dev("user-a", "org-a"), null))
        assertFalse(canBackfillProfile(client, client, stored, otherUser, null))
        assertFalse(canBackfillProfile(client, client, stored, otherOrg, null))
    }

    @Test
    fun preservesNameCorrectedWhileWaiting() {
        assertFalse(canBackfillProfile(client, client, stored, stored, "Corrected"))
    }
}
