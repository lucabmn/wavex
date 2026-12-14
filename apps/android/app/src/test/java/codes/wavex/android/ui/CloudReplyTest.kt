package codes.wavex.android.ui

import codes.wavex.android.core.CloudStore
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.wavex_core.CloudAccountInfo

class CloudReplyTest {
    @Test
    fun accountReplyOnlyUpdatesItsOriginalClient() {
        val owner = Any()
        val current = mapOf("other" to emptyList<CloudAccountInfo>())
        val reply = CloudStore.updatedAccounts(current, "one", emptyList(), owner, owner)
        assertEquals(setOf("one", "other"), reply?.keys)
        assertNull(CloudStore.updatedAccounts(current, "one", emptyList(), owner, Any()))
        assertNull(CloudStore.updatedAccounts(current, "one", emptyList(), owner, null))
    }
}
