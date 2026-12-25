//! A tool the user registered: any tool that speaks the Agent Client Protocol. Nothing here is
//! about one of them. What the tool says of itself once it is started decides what it can do.

use super::acp::{self, AvailableCommand, Initialized, Part, Probing, Reopening, Session};
use super::*;
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde_json::{Map, Value, json};
use std::io;
use std::path::PathBuf;

const NOTE: &str = "Devbox는 이 도구가 폴더의 어떤 설정을 쓰는지 모릅니다. 믿는 폴더에서만 쓰세요.";

/// `No` is what the protocol has no words for. The history a tool says again when it opens a
/// conversation looks like new answers, so it is not used.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{No, Unknown};
    use SupportItem::*;
    [
        (Approval, Unknown),
        (Question, Unknown),
        (Interrupt, Unknown),
        (Steer, No),
        (Resume, Unknown),
        (History, No),
        (Commands, Unknown),
        (Context, Unknown),
        (Compact, No),
        (Work, No),
        (Delegation, Unknown),
    ]
};

pub struct Registered;

impl Tool for Registered {
    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: false,
            compact: false,
            // That is how the protocol gives a command.
            slash_text: true,
            stops_subagents: false,
            work: false,
            images: false,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
    }

    fn recall(&self, open: &mut Open, _place: &Place<'_>) -> io::Result<()> {
        acp::recall(open);
        Ok(())
    }

    /// The profile has all of them.
    fn arguments(&self, _open: &Open) -> Vec<String> {
        Vec::new()
    }

    fn trust_files(&self, _place: &Place<'_>) -> io::Result<TrustFiles> {
        Ok(TrustFiles {
            unresolved: Vec::new(),
            ask_each_time: false,
            files: Vec::new(),
            asks: true,
            without: false,
            note: Some(NOTE.into()),
        })
    }

    fn permissions(
        &self,
        _trust: FolderSettings,
        _shown: &[PathBuf],
        _command: &str,
    ) -> Vec<PermissionChoice> {
        Vec::new()
    }

    fn applies(&self, _key: SettingKey, _value: Option<&str>) -> Applies {
        Applies::ByItself
    }

    fn resume_proven(&self) -> Option<&'static str> {
        None
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session::new(&Registered, open))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        Some(Box::new(Session::load(&Registered, saved)?))
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
        (Vec::new(), Box::new(Probing::new(&Registered, client)))
    }

    fn ignored(&self, _words: &[String]) -> Vec<IgnoredOption> {
        Vec::new()
    }
}

impl Part for Registered {
    /// What is left out counts as false. It is said all the same, for a tool that does not know
    /// that.
    fn announce(&self) -> Map<String, Value> {
        Map::from_iter([
            (
                "fs".into(),
                json!({"readTextFile": false, "writeTextFile": false}),
            ),
            ("terminal".into(), json!(false)),
        ])
    }

    fn named<'a>(&self, told: &'a Initialized) -> Option<&'a str> {
        told.name.as_deref()
    }

    /// Nothing is told again with the first, so it goes before the other.
    fn reopening(&self, told: &Initialized) -> Reopening {
        match (told.resumes, told.loads) {
            (true, _) => Reopening::Resume,
            (false, true) => Reopening::Load,
            (false, false) => Reopening::Not,
        }
    }

    fn own_options(&self) -> bool {
        true
    }

    /// A command named `compact` is one like the others: nobody knows what it does.
    fn offered<'a>(&self, commands: &'a [AvailableCommand]) -> Vec<&'a AvailableCommand> {
        commands.iter().collect()
    }
}
