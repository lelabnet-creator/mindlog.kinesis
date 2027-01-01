//! Rendering through wgpu, on Vulkan.
//!
//! wgpu draws; it knows nothing of the buffers other programs share, nor of
//! the fences the kernel carries from one of them to the next. This crate
//! adds both, and keeps the `unsafe` they need to itself:
//!
//! - [`Carte`] opens the card of a screen;
//! - [`Carte::import`] reads the buffer of a client ([`tampons`]);
//! - [`Carte::create_shared`] makes a buffer a screen can show;
//! - [`Carte::submit`] draws after the fences it is given, and returns the
//!   one that says when it is done ([`barrieres`]).

mod barrieres;
mod carte;
mod tampons;

pub use barrieres::Emprunt;
pub use carte::Carte;
pub use tampons::{Partagee, format_of};
pub use wgpu;
