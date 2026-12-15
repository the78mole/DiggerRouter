//! Connection of a run to the outside: cancellation and progress messages.
//!
//! @relation(SIG-006, RTE-041, scope=file)

use serde::Serialize;
use std::sync::atomic::AtomicBool;

/// State of the run, reported before every net (SIG-006).
///
/// @relation(SIG-006, scope=function)
#[derive(Clone, Debug, Serialize)]
pub struct Progress<'a> {
    /// Number of the run, from 1. From the second on the core repeats the
    /// routing (RK-071, RK-059).
    ///
    /// @relation(RK-059, scope=function)
    pub attempt: u32,
    /// Number of the pass, from 1.
    pub pass: u32,
    /// The net that the core routes now.
    pub net: &'a str,
    /// Position of the net in this pass, from 1, and their number.
    pub index: usize,
    pub count: usize,
    /// Number of nets that are already complete, and number of all nets.
    pub complete: usize,
    pub total: usize,
    /// The core no longer routes, it improves the result (RK-057).
    ///
    /// @relation(RK-057, scope=function)
    pub optimizing: bool,
}

/// Connection of the run to the outside: cancellation and messages about the
/// state.
pub struct Control<'a> {
    /// Once set to `true`, the core ends the run with the state reached.
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(&Progress),
}
