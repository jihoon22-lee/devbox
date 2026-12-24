//! What one tool does differently. The defaults are the protocol as it is written.

use super::wire::{ErrorReply, Initialized};
use crate::adapter::Tool;
use serde_json::{Map, Value};

pub(in crate::adapter) trait Part: Tool {
    /// The lowest version that is opened.
    fn needs(&self) -> Option<&'static str> {
        None
    }
    /// Laid over `clientCapabilities`, field by field.
    fn announce(&self) -> Map<String, Value> {
        Map::new()
    }
    /// The tool said it takes an instruction into a running turn.
    fn steers(&self, _told: &Initialized) -> bool {
        false
    }
    /// The tool tells which background work it has.
    fn works(&self, _told: &Initialized) -> bool {
        false
    }
    /// The folder of a conversation is looked up before it is resumed.
    fn lists_first(&self) -> bool {
        false
    }
    /// This error says that there is no such conversation.
    fn gone(&self, _error: &ErrorReply) -> bool {
        false
    }
}
