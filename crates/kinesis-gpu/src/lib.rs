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
//!   one that says when it is done ([`barrieres`]);
//! - [`Rendu`] is the renderer Smithay draws the scene with ([`rendu`]), and
//!   [`Programme`] a shader of ours ([`programmes`]).

mod barrieres;
mod carte;
mod programmes;
mod rendu;
mod tampons;
mod versements;

pub use barrieres::{Barriere, Emprunt};
pub use carte::Carte;
pub use programmes::Programme;
pub use rendu::{Cible, Copie, Erreur, Rendu, Texture, Trame};
pub use tampons::{Partagee, format_of};
pub use wgpu;
