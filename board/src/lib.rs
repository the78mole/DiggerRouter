//! Board model of DiggerRouter: the description of a PCB and the questions
//! one can ask it, without any routing or placement logic.
//!
//! The routing core of DiggerRouter (`digger-core`) builds on this library,
//! and other tools can do the same, for example the placement core of
//! DenTiler. Both then read the same board in the same way and compute the
//! same clearances and connections. The library does not know KiCad and does
//! not depend on the routing core (ARCH-021).
//!
//! # Structure
//!
//! - [`model`]: the board as plain data, read from and written to JSON:
//!   stackup, design rules, net classes, nets, components, pads, tracks,
//!   vias, copper zones, graphics on copper, keepout areas and the board
//!   edge,
//! - [`geom`]: exact geometry on integers in nanometres: points, bounding
//!   boxes, polygons with holes, distance predicates, arcs as polylines,
//! - [`connectivity`]: the copper of every net and which of it is
//!   electrically connected, following the ratsnest of KiCad,
//! - [`status`]: per net the endpoints, how many of them are connected, the
//!   length and the edges of the minimum spanning tree and the routed
//!   length,
//! - [`violations`]: places where the copper of the board already violates a
//!   clearance,
//! - [`error`]: what the library rejects in a board.
//!
//! # Conventions
//!
//! - Lengths and coordinates are nanometres as `i64`, as in KiCad. `y` grows
//!   downwards.
//! - Decisions about clearances and connections are computed exactly on
//!   integers, no predicate rounds (RK-005).
//! - Layers are named as in KiCad (`F.Cu`, `In1.Cu`, ..., `B.Cu`). Functions
//!   that return a layer as a number mean the index into
//!   [`model::Board::layers`], top first.
//! - Nothing here is random and nothing depends on the clock: the same board
//!   gives the same answer.
//!
//! # Example
//!
//! Reading a board and asking how far it is routed:
//!
//! ```
//! use digger_board::model::Board;
//! use digger_board::status::{board_status, RoutingState};
//!
//! let board = Board::from_json(
//!     r#"{"layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
//!         "pads": [
//!           {"id": "p1", "net": "A", "position": [0, 0], "shapes": [{"layer": "F.Cu",
//!            "polygons": [{"outline": [[-500000, -500000], [500000, -500000],
//!                                      [500000, 500000], [-500000, 500000]]}]}]},
//!           {"id": "p2", "net": "A", "position": [10000000, 0], "shapes": [{"layer": "F.Cu",
//!            "polygons": [{"outline": [[9500000, -500000], [10500000, -500000],
//!                                      [10500000, 500000], [9500000, 500000]]}]}]}
//!         ]}"#,
//! )
//! .unwrap();
//!
//! let status = board_status(&board, false).unwrap();
//! let net = &status.nets[0];
//! assert_eq!(net.name, "A");
//! assert_eq!((net.connected, net.endpoints), (0, 2));
//! assert_eq!(net.state, RoutingState::Unrouted);
//! // The shortest possible connection: 10 mm between the two pads.
//! assert_eq!(net.min_length, 10_000_000);
//! ```
//!
//! # What does not belong here
//!
//! Path search, costs, shoving, ripping up, the order of the nets, the
//! options of a routing run and the protocol between plugin and core stay in
//! `digger-core`. Placement logic stays in the tool that places. A function
//! belongs into this library if it answers a question about the board as it
//! is, and not if it decides what to change.
//!
//! @relation(ARCH-021, ARCH-023, ARCH-024, scope=file)

#![deny(missing_docs)]

pub mod connectivity;
pub mod error;
pub mod geom;
pub mod model;
pub mod status;
pub mod violations;
