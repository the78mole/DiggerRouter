//! Routing core of DiggerRouter.
//!
//! The Python plugin reads the board through the IPC API of KiCad, passes it
//! to this core as JSON and gets the result back as JSON (see [`protocol`]).
//! The core does not know KiCad.
//!
//! The description of the board is a library of its own, `digger_board`: data
//! model, exact geometry, connectivity, routing state per net and the rule
//! violations that the board already contains (ARCH-021). This crate adds
//! what decides about new copper.
//!
//! Structure:
//! - [`zone_islands`]: copper zones that new copper can split,
//! - [`route`]: gridless path search for new tracks and vias,
//! - [`protocol`]: requests and answers between plugin and core.
//!
//! @relation(ARCH-003, ARCH-014, ARCH-021, scope=file)

pub mod protocol;
pub mod route;
pub mod zone_islands;

/// Version of the core, fixed at build time (see `build.rs`).
pub const VERSION: &str = env!("DIGGER_CORE_VERSION");
