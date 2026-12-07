//! Routing-Kern von DiggerRouter.
//!
//! Das Python-Plugin liest die Platine über die IPC-API von KiCad, übergibt
//! sie als JSON an diesen Kern und bekommt das Ergebnis als JSON zurück
//! (siehe [`protocol`]). Der Kern kennt KiCad nicht.
//!
//! Aufbau:
//! - [`geom`]: exakte Ganzzahl-Geometrie in Nanometern,
//! - [`model`]: Datenmodell der Platine, wie es das Plugin liefert,
//! - [`connectivity`]: welches Kupfer eines Netzes zusammenhängt,
//! - [`planes`]: Kupferflächen, die neues Kupfer zerteilen kann,
//! - [`status`]: Routing-Stand je Netz,
//! - [`route`]: Wegsuche ohne Raster für neue Leiterbahnen und Vias,
//! - [`violations`]: Regelverletzungen, die die Platine schon enthält,
//! - [`protocol`]: Anfragen und Antworten zwischen Plugin und Kern.
//!
//! @relation(ARCH-003, ARCH-013, scope=file)

pub mod connectivity;
pub mod geom;
pub mod model;
pub mod planes;
pub mod protocol;
pub mod route;
pub mod status;
pub mod violations;

/// Version des Kerns, beim Bauen festgelegt (siehe `build.rs`).
pub const VERSION: &str = env!("DIGGER_CORE_VERSION");
