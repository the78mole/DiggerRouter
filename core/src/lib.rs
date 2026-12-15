//! Routing core of DiggerRouter.
//!
//! The Python plugin reads the board through the IPC API of KiCad, passes it
//! to this core as JSON and gets the result back as JSON (see [`protocol`]).
//! The core does not know KiCad.
//!
//! Structure:
//! - [`geom`]: exact integer geometry in nanometres,
//! - [`model`]: data model of the board as the plugin delivers it,
//! - [`connectivity`]: which copper of a net is connected,
//! - [`error`]: what can be wrong with a board,
//! - [`zone_islands`]: copper zones that new copper can split,
//! - [`status`]: routing state per net,
//! - [`route`]: gridless path search for new tracks and vias,
//! - [`violations`]: rule violations that the board already contains,
//! - [`protocol`]: requests and answers between plugin and core.
//!
//! @relation(ARCH-003, ARCH-014, scope=file)

pub mod connectivity;
pub mod error;
pub mod geom;
pub mod model;
pub mod protocol;
pub mod route;
pub mod status;
pub mod violations;
pub mod zone_islands;

/// Version of the core, fixed at build time (see `build.rs`).
pub const VERSION: &str = env!("DIGGER_CORE_VERSION");
