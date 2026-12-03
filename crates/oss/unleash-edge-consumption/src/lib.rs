// Nothing in Edge uses the window yet; the metering middleware will.
#[cfg_attr(not(feature = "bench"), allow(dead_code))]
mod counter;
mod token_key;
#[cfg_attr(not(feature = "bench"), allow(dead_code))]
mod window;

pub use token_key::{InvalidSelector, TokenKey};

/// `benches/` compiles as a separate crate, so it only sees public items.
#[cfg(feature = "bench")]
#[doc(hidden)]
pub mod bench {
    pub use crate::counter::Counter;
    pub use crate::window::OpenWindow;
}
