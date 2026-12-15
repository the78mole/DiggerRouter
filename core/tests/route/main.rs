//! Routing through the protocol as the plugin calls it. The test checks the
//! clearances with a computation of its own, independent of the geometry of
//! the core.

mod angles;
mod basics;
mod common;
mod dissolve;
mod options;
mod pads;
mod passes;
#[path = "../shared/mod.rs"]
mod shared;
mod shove;
mod tidy;
mod vias;
mod zones;
