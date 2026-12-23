//! Conversations: what is stored of them, and the one way it is written.
//!
//! The three numbers mean different things: `position` is the order on the screen, `change`
//! counts written items for reading on, and `head` says that the state around them changed.

pub mod live;
pub mod model;
pub mod store;
mod timeline;
mod write;

pub use write::ChatWrite;

#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod timeline_tests;
