//! A tool that changes nothing: the protocol as it is written.

use super::{Initialized, Part, Session};
use crate::adapter::*;
use crate::model::{Applies, PermissionChoice, SettingKey};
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
                    work: true,
                }
            }

            fn arguments(&self, _open: &Open) -> Vec<String> {
                vec!["acp".into()]
            }

            fn trust_files(&self, _place: &Place<'_>) -> io::Result<TrustFiles> {
                Ok(TrustFiles {
                    files: Vec::new(),
                    without: false,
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
        }

        impl Part for $name {
            $($item)*
        }
    };
}

plain!(Plain, {});
// The same, of a tool that says it takes an instruction into a running turn.
plain!(PlainSteers, {
    fn steers(&self, _told: &Initialized) -> bool {
        true
    }
});
