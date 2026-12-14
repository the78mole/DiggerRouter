//! Routen über das Protokoll, wie es das Plugin aufruft. Die Abstände prüft
//! der Test mit eigener Rechnung, unabhängig von der Geometrie des Kerns.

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
