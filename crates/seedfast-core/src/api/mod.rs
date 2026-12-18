//! The qBittorrent Web API: a signed-in session and its errors.

mod error;
mod session;

pub use error::ApiError;
pub use session::Session;
