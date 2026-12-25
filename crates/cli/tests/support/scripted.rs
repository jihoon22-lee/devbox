//! A daemon with the scripted tool of any of the tools, for what is the same with all of them.

use super::{
    acp::{ANTIGRAVITY, Acp, AcpChat, OPENCODE, REGISTERED},
    chat::{Chat, PATIENCE},
    claude::Claude,
    codex::Codex,
    rpc::{OMP, PI, Rpc, RpcChat},
};
use devbox_cli::client::Client;
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Claude,
    Codex,
    OpenCode,
    Antigravity,
    Pi,
    Omp,
    /// One the user registered.
    Registered,
}

/// The scripted Codex has one model of its own, which leaves nothing to change to.
fn codex_model(id: &str, usual: bool) -> Value {
    json!({"id":id,"model":id,"displayName":id,"hidden":false,"isDefault":usual,
        "defaultReasoningEffort":"medium",
        "supportedReasoningEfforts":[{"reasoningEffort":"medium","description":""}]})
}

/// A daemon with the scripted tool.
pub enum Scripted {
    Claude(Claude),
    Codex(Codex),
    Acp(AcpChat),
    Rpc(RpcChat),
}

impl Scripted {
    pub fn launched(tool: Tool) -> Self {
        let acp = |tool: Acp| Self::Acp(AcpChat::launched(tool, json!({})));
        let rpc = |tool: Rpc| Self::Rpc(RpcChat::launched(tool, json!({})));
        match tool {
            Tool::Claude => Self::Claude(Claude::launched(json!({}))),
            Tool::Codex => {
                let models = [codex_model("m1", true), codex_model("m2", false)];
                Self::Codex(Codex::launched(json!({"models":models})))
            }
            Tool::OpenCode => acp(OPENCODE),
            Tool::Antigravity => acp(ANTIGRAVITY),
            Tool::Pi => rpc(PI),
            Tool::Omp => rpc(OMP),
            Tool::Registered => acp(REGISTERED),
        }
    }

    pub fn chat(&self) -> &Chat {
        match self {
            Self::Claude(one) => &one.chat,
            Self::Codex(one) => &one.chat,
            Self::Acp(one) => &one.chat,
            Self::Rpc(one) => &one.chat,
        }
    }

    pub async fn restart(&mut self) -> Client {
        let chat = match self {
            Self::Claude(one) => &mut one.chat,
            Self::Codex(one) => &mut one.chat,
            Self::Acp(one) => &mut one.chat,
            Self::Rpc(one) => &mut one.chat,
        };
        chat.terminate(PATIENCE).await;
        chat.relaunch();
        chat.daemon.client().await
    }

    /// A start with the permission that has the tool ask, where it has one.
    pub fn request(&self, prompt: &str) -> Value {
        match self {
            Self::Claude(one) => one.request(prompt),
            Self::Codex(one) => one.request(prompt),
            Self::Acp(one) => one.asking(prompt),
            Self::Rpc(one) => one.request(prompt),
        }
    }

    pub fn received(&self) -> Vec<Value> {
        match self {
            Self::Claude(one) => one.received(),
            Self::Codex(one) => one.received(),
            Self::Acp(one) => one.received(),
            Self::Rpc(one) => one.received(),
        }
    }

    /// The text of each instruction the tool was given, in their order.
    pub fn told(&self) -> Vec<String> {
        match self {
            Self::Claude(one) => one.told(),
            Self::Codex(one) => one.told(),
            Self::Acp(one) => one.told(),
            Self::Rpc(one) => one.told(),
        }
    }

    pub fn tools(&self) -> Vec<i32> {
        match self {
            Self::Claude(one) => one.tools(),
            Self::Codex(one) => one.servers(),
            Self::Acp(one) => one.tools(),
            Self::Rpc(one) => one.tools(),
        }
    }
}
