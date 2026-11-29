//! Elements tests find by name.

use gpui::{div, prelude::*, Div};

/// A box tests find as `name`, for elements that cannot be named themselves.
pub fn marked(name: impl Into<String>) -> Div {
    let name = name.into();
    div().debug_selector(move || name)
}
