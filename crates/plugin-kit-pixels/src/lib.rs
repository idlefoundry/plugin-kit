//! Software editors' drawing machinery: damage tracking, sparse & compacted pixel layers,
//! clipped SWAR composition and scaled window conversion, phosphor coverage/blur/tint,
//! stack-buffered zero-allocation AA vector rasterization, and L1-resident rotated sprite
//! stamping.
//!
//! Rebuild each damaged place from its background and layers in order. Clip a component's
//! incoming changes before merging them with its own, so an off-component change does not
//! enlarge its work. The plug-in supplies every picture, colour and measurement.
//! Window ownership, repaint events and platform presentation stay in its adapter.

mod compose;
mod damage;
pub mod glow;
pub mod raster;
mod sparse;
pub mod sprite;

pub use compose::{
    convert, convert_region_scaled_into, convert_scaled, convert_scaled_into, copy, over,
};
pub use damage::{Damage, Rect};
pub use glow::Coverage;
pub use resvg::tiny_skia;
pub use sparse::Sparse;
pub use sprite::{CompactLayer, SpriteCell};
