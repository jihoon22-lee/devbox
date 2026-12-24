//! What one tool does differently. The defaults are the protocol as it is written.

use super::wire::{ErrorReply, Initialized, SessionReply};
use crate::adapter::{Open, Tool};
use crate::model::ReportedPermission;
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
    /// The values of the opening reply are the tool's own settings.
    fn knows_defaults(&self, resumed: bool) -> bool {
        !resumed
    }
    /// The efforts of a model that is not the one in use. `None` = not told.
    fn efforts(&self, _told: &SessionReply, _model: &str) -> Option<Vec<String>> {
        None
    }
    /// The effort that stands for not choosing one.
    fn no_effort(&self) -> Option<&'static str> {
        None
    }
    /// The mode to set while opening. `now` = the value of the mode in use.
    fn mode_wish<'a>(&self, _open: &'a Open, _now: Option<&str>) -> Option<&'a str> {
        None
    }
    /// `mode` = the value and the name of the mode in use.
    fn permission(&self, _open: &Open, mode: Option<(&str, &str)>) -> ReportedPermission {
        ReportedPermission {
            value: None,
            detail: mode.map_or_else(String::new, |(_, name)| name.into()),
        }
    }
}
