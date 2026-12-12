//! Renderer-independent models for standalone audio applications.
//!
//! Build a [Picker] from the runtime snapshot when opening settings. Draw its
//! [settings::choices], edit the draft and [apply](Picker::apply) explicitly.
//! Call [Picker::poll] from the UI timer until the receipt arrives. Dropping
//! the picker discards unsubmitted edits. A queued request can still complete.
//! One [Alerts] per runtime can prompt the user on a new warning or error.
//! [ErrorDialog] also works after the runtime has shut down.

mod error;
mod picker;
pub mod settings;

pub use error::{Alerts, ErrorDialog};
pub use picker::Picker;
