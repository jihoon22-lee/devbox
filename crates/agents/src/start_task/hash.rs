use super::{AgentMode, Result, StartAgentTask, StartTarget};
use devbox_protocol::Internal;
use sha2::{Digest, Sha256};
/// What makes two requests the same one: everything but the ID and the answers to a question about
/// the folder or the conversation, as received.
pub(crate) fn content_hash(p: &StartAgentTask) -> Result<String> {
    let mut target = p.target.clone();
    if let StartTarget::Past { alone, .. } = &mut target {
        *alone = false;
    }
    let before = (&target, &p.title, &p.profile, &p.prompt);
    // A request without a mode and settings hashes as it did before they existed.
    let content = if let Some(pairs) = &p.delegation {
        if p.handover {
            serde_json::to_vec(&(before, p.mode, &p.settings, pairs, "handover"))
        } else {
            serde_json::to_vec(&(before, p.mode, &p.settings, pairs))
        }
    } else if p.handover {
        serde_json::to_vec(&(before, p.mode, &p.settings, "handover"))
    } else if p.mode == AgentMode::Cli && p.settings.is_none() {
        serde_json::to_vec(&before)
    } else {
        serde_json::to_vec(&(before, p.mode, &p.settings))
    }
    .internal("encode start request")?;
    Ok(format!("{:x}", Sha256::digest(content)))
}
