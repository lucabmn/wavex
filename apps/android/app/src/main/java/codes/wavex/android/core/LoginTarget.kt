package codes.wavex.android.core

import java.security.MessageDigest

internal class LoginTarget private constructor(val edgeUrl: String, private val testClient: String?) {
    companion object {
        fun forBuild(
            debug: Boolean,
            packageName: String,
            edge: String,
            client: String,
            productionEdge: String,
        ): LoginTarget {
            if (edge.isEmpty() && client.isEmpty()) {
                require(packageName == "codes.wavex.android")
                return LoginTarget(productionEdge, null)
            }
            // Gradle validates the public pair. Verify its sandbox before opening any stores.
            require(debug && edge.isNotEmpty() && client.isNotEmpty() && edge != productionEdge)
            val digest = MessageDigest.getInstance("SHA-256").digest("$edge\n$client".toByteArray())
                .joinToString("") { "%02x".format(it) }
            require(packageName == "codes.wavex.android.test$digest")
            return LoginTarget(edge, client)
        }
    }

    /** Accept only the core's authorize URL. Leave its encoded redirect and state byte-for-byte intact. */
    fun authorizeUrl(coreUrl: String): String? {
        val client = testClient ?: return coreUrl
        if (!coreUrl.startsWith("https://api.workos.com/user_management/authorize?")) return null
        val query = coreUrl.substringAfter('?').split('&').toMutableList()
        val index = query.indices.singleOrNull { query[it].startsWith("client_id=") } ?: return null
        if (query[index] != "client_id=client_01M98DYBTJS1G1N5WB38JH09V7") return null
        query[index] = "client_id=$client"
        return coreUrl.substringBefore('?') + "?" + query.joinToString("&")
    }
}
