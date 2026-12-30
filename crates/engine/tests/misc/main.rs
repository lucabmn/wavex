mod pi_resume;
mod osc7501;
// Their agents are shell scripts, which Windows can't start.
#[cfg(unix)]
mod codex_subagents;
#[cfg(unix)]
mod claude_subagents;
mod local_profiles;
mod self_presence;
