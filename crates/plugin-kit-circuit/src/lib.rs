//! A transcribed circuit in real time: an instrument's typed parts ([`part`]) and
//! device cards ([`devices`]) become node equations ([`net`]), an operating point ([`dc`]), a
//! state space with its exact modal steps and its reduction ([`ss`], [`red`]), and a stepper
//! ([`run`]) that advances the linear network exactly in discrete time and solves each
//! nonlinear device by ngspice's equations ([`dev`]) with SPICE's junction limiting; [`live`]
//! steps the same equations for speed (the live engine) and [`fast`]
//! a reduced system with only its moving devices; [`over`] runs a model at twice the host's
//! rate. The engine began in one instrument's plug-in and moved here unchanged but for its
//! names and its boundary with the circuit, which an
//! instrument now supplies: its parts, its [`devices::Library`] and its rails. Each instrument
//! builds its own voice on it (how a voice is struck and rings stays with its instrument).

// The solvers index several arrays by one index, as their equations do (a mode's state, its
// weights, its increments); iterators zipped four ways read worse and change nothing.
#![allow(clippy::needless_range_loop)]

pub mod cancel;
pub mod dc;
pub mod dev;
pub mod devices;
pub mod fast;
pub mod la;
pub mod live;
pub mod net;
pub mod over;
pub mod part;
pub mod red;
pub mod run;
pub mod serial;
pub mod sim;
pub mod ss;

/// A non-finite voltage at a circuit input is treated as silence.
#[inline]
fn source_voltage(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod generic_tests;
