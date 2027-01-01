//! One common model of a conversation: what is stored and what the app is shown, whichever tool
//! it came from. It knows nothing about the adapters.

mod item;
mod plan;
mod request;
mod settings;
pub mod text;

pub use item::*;
pub use plan::*;
pub use request::*;
pub use settings::*;

#[cfg(test)]
mod tests;
