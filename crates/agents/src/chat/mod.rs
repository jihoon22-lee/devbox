//! Conversations: what is stored of them, and the one way it is written.
//!
//! The three numbers mean different things: `position` is the order on the screen, `change`
//! counts written items for reading on, and `head` says that the state around them changed.

pub mod apply;
pub mod live;
pub mod model;
pub mod state;
pub mod store;
mod timeline;
mod write;

pub use write::ChatWrite;

#[cfg(test)]
mod apply_end_tests;
#[cfg(test)]
mod apply_fixture;
#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod timeline_tests;
