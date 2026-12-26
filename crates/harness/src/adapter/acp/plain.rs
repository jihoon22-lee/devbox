//! A tool that changes nothing: the protocol as it is written.

use super::{Child, Initialized, News, Part, Probing, Session};
use crate::adapter::*;
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::io;
use std::path::PathBuf;

macro_rules! plain {
    ($name:ident, { $($item:item)* }) => {
        pub(super) struct $name;

        impl Tool for $name {
            fn features(&self) -> ChatFeatures {
                ChatFeatures {
                    steer: true,
                    compact: true,
                    slash_text: true,
                    stops_subagents: false,
                    work: true,
                    images: true,
                }
            }

            fn images(&self) -> ImageForm {
                ImageForm::Bytes
            }

            fn arguments(&self, _open: &Open) -> Vec<String> {
                vec!["acp".into()]
            }

            fn trust_files(&self, _place: &Place<'_>) -> io::Result<TrustFiles> {
                Ok(TrustFiles {
                    unresolved: Vec::new(),
                    ask_each_time: false,
                    files: Vec::new(),
                    asks: false,
                    without: false,
                    note: None,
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
                Box::new(Session::new(&$name, open))
            }

            fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
                Some(Box::new(Session::load(&$name, saved)?))
            }

            fn support(&self) -> &'static [(SupportItem, Support)] {
                &[]
            }

            fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
                let arguments = self.arguments(&Open::default());
                (arguments, Box::new(Probing::new(&$name, client)))
            }

            fn ignored(&self, _words: &[String]) -> Vec<IgnoredOption> {
                Vec::new()
            }
        }

        impl Part for $name {
            $($item)*
        }
    };
}

plain!(Plain, {});
// A made-up tool with both kinds of work: `made/child` names a subagent that runs, and a call
// named `later` goes on after its turn.
plain!(PlainWorks, {
    fn child(&self, method: &str, params: &RawValue) -> Option<Child> {
        (method == "made/child").then(|| Child {
            of: "n1".into(),
            id: params.get().into(),
            news: News::Runs {
                title: "kid".into(),
            },
        })
    }

    fn lasting(&self, name: &str, _input: &Map<String, Value>) -> Option<String> {
        (name == "later").then(|| name.into())
    }
});
// The same, of a tool that says it takes an instruction into a running turn.
plain!(PlainSteers, {
    fn steers(&self, _told: &Initialized) -> bool {
        true
    }
});
