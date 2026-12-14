package codes.wavex.android.core

import uniffi.wavex_core.TeamChatReadOnly

/**
 * What the core said when something was written into a team's chat that is
 * only read (`CoreException.ReadOnly`). Here, beside `CloudStore.message`,
 * so the core's errors and the team pages say it the same way.
 */
fun readOnlyRefusal(why: TeamChatReadOnly): String = when (why) {
    TeamChatReadOnly.STARTED_BY_AGENT -> "The agent started this chat. It can be read, not written in."
    TeamChatReadOnly.AGENT_ARCHIVED -> "This agent was archived. Its chats can be read, not written in."
    TeamChatReadOnly.AGENT_HOMELESS -> "This agent's device isn't available. Its chats can be read, not written in."
    TeamChatReadOnly.NO_RIGHT -> "You aren't allowed to use this agent. Its chats can be archived or deleted, not opened."
}
