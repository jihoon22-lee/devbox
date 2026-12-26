use crate::chat::model::ChatFailure;
use devbox_harness::adapter::OpenFailure;
use std::io;

#[derive(Debug)]
pub(in crate::chat) enum LaunchError {
    SocketTooLong,
    /// Nothing was started. `text` is the sentence for the screen.
    Refused {
        text: String,
    },
    Failed {
        output: String,
    },
    NoAnswer,
    /// The tool was not started: opened, it would not do what the user agreed to.
    Open {
        why: OpenFailure,
    },
}

impl LaunchError {
    pub(in crate::chat) fn refused() -> Self {
        Self::Refused {
            text: String::new(),
        }
    }

    /// Without a variable that narrows its rights the tool would run unlike chosen.
    pub(in crate::chat) fn no_variables(kind: io::ErrorKind) -> Self {
        let text = match kind {
            io::ErrorKind::InvalidData => {
                "도구의 설정 파일을 읽지 못해 시작하지 않았습니다. 설정 파일의 형식과 읽기 권한을 확인해 보세요."
            }
            _ => "도구에 줄 환경 변수를 만들지 못했습니다.",
        };
        Self::Refused { text: text.into() }
    }

    pub(in crate::chat) fn failure(self) -> ChatFailure {
        let text = match self {
            Self::Refused { text } => text,
            Self::Failed { output } => output,
            Self::SocketTooLong | Self::NoAnswer => String::new(),
            Self::Open { why } => return ChatFailure::Open { why },
        };
        ChatFailure::Start { text }
    }
}
