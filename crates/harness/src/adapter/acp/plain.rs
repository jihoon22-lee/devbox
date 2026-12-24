//! A tool that changes nothing: the protocol as it is written.

use super::{Part, Session};
use crate::adapter::*;
use crate::model::{Applies, PermissionChoice, SettingKey};
use std::io;
use std::path::PathBuf;

pub(super) struct Plain;

impl Tool for Plain {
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
        Box::new(Session::new(&Plain, open))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        Some(Box::new(Session::load(&Plain, saved)?))
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &[]
    }
}

impl Part for Plain {}
