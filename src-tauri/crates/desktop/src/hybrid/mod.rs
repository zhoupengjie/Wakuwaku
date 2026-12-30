//! Native renderers receive a view, never the app settings or command surface.
//! All decisions, including replay protection and the choice of device, live in the host.
pub mod pipe;
mod policy;
mod wire;
pub use policy::*;
#[cfg(test)]
mod tests;
pub use wire::*;
