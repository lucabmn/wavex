package codes.wavex.android.core

import uniffi.wavex_core.Credentials

internal fun <T : Any> canBackfillProfile(
    client: T,
    currentClient: T?,
    stored: Credentials.WorkOs,
    current: Credentials?,
    orgName: String?,
): Boolean = client === currentClient &&
    current is Credentials.WorkOs &&
    current.userId == stored.userId &&
    current.orgId == stored.orgId &&
    orgName == null
