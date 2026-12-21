//! What can be wrong with a board that the plugin hands over.
//!
//! @relation(ARCH-009, RK-092, scope=file)

use crate::connectivity::MAX_LAYERS;

#[derive(Debug)]
pub enum ModelError {
    UnknownLayer {
        layer: String,
        item: String,
    },
    /// The board has more copper layers than the core manages.
    TooManyLayers {
        count: usize,
    },
    /// The drill hole of a via is not smaller than its diameter.
    InvalidVia {
        net: String,
        diameter: i64,
        drill: i64,
    },
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelError::UnknownLayer { layer, item } => {
                write!(f, "Item {item} lies on the unknown layer {layer:?}")
            }
            ModelError::TooManyLayers { count } => write!(
                f,
                "The board has {count} copper layers. DiggerRouter manages at most {MAX_LAYERS}."
            ),
            ModelError::InvalidVia {
                net,
                diameter,
                drill,
            } => write!(
                f,
                "The net class of {net:?} requires vias with {} mm diameter and {} mm drill hole. \
                 The drill hole has to be smaller than the via.",
                *diameter as f64 / 1e6,
                *drill as f64 / 1e6
            ),
        }
    }
}

impl std::error::Error for ModelError {}
