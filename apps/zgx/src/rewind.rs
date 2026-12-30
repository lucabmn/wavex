use zgx_script::ScriptHost;

use crate::engine;
use crate::plugins::{json_value, value_json};
use crate::pr_care::rename;

pub fn install(host: &ScriptHost) {
    for (action, method) in
        [("rewind.plan", "PlanChatRewind"), ("rewind.start", "RewindChat"), ("rewind.undo", "UndoChatRewind")]
    {
        host.async_action(action, move |args| {
            let allowed = crate::plugins::preview::refuse(action);
            let params = rename(value_json(&args), false);
            async move {
                allowed?;
                let reply = engine::get().call(method, params).await?;
                Ok(json_value(&rename(reply, true)))
            }
        });
    }
}
