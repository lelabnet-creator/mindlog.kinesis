//! A drag that comes from X11, offered to a Wayland window before the X11
//! side said where the drag is (QUO-22). Smithay offers it without any
//! action, so the drop is refused; and a text asked for this early is
//! requested in the name of the giver, so it never comes back
//! (`xwayland/xwm/dnd.rs`, `convert_selection(drag.owner, …)`). Here the offer
//! says the copy at once, and the request waits for the place.

use std::any::Any;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::input::dnd::{DndAction, Source, SourceMetadata};
use smithay::utils::IsAlive;
use smithay::xwayland::xwm::XwmId;
use tracing::warn;

/// How long an X11 program may take to say where its drag is.
const PATIENCE: Duration = Duration::from_secs(5);
const PAS: Duration = Duration::from_millis(5);

/// The source of a drag, as the Wayland windows see it.
#[derive(Debug)]
pub struct Patiente<S> {
    source: Arc<S>,
    x11: bool,
}

impl<S: Source> Patiente<S> {
    pub fn new(source: Arc<S>, xwm: Option<XwmId>) -> Self {
        let x11 = xwm.is_some_and(|xwm| source.is_client_local(&xwm));
        Self { source, x11 }
    }
}

/// True until the first `XdndPosition`: it brings the actions.
fn is_mute<S: Source>(source: &S) -> bool {
    source
        .metadata()
        .is_some_and(|dites| dites.dnd_actions.is_empty())
}

impl<S: Source> IsAlive for Patiente<S> {
    fn alive(&self) -> bool {
        self.source.alive()
    }
}

impl<S: Source> Source for Patiente<S> {
    fn is_client_local(&self, cible: &dyn Any) -> bool {
        self.source.is_client_local(cible)
    }

    fn metadata(&self) -> Option<SourceMetadata> {
        let mut dites = self.source.metadata()?;
        // XDND always knows the copy.
        if self.x11 && dites.dnd_actions.is_empty() {
            dites.dnd_actions.push(DndAction::Copy);
        }
        Some(dites)
    }

    fn accepted(&self, sorte: Option<String>) {
        self.source.accepted(sorte);
    }

    fn choose_action(&self, action: DndAction) {
        self.source.choose_action(action);
    }

    fn send(&self, sorte: &str, fd: OwnedFd) {
        if !self.x11 || !is_mute(&*self.source) {
            self.source.send(sorte, fd);
            return;
        }
        let (source, sorte) = (self.source.clone(), sorte.to_owned());
        // Rare and short: a thread of its own, not a timer the source has no
        // loop for. Out of patience, the descriptor closes and the window
        // reads an empty text instead of waiting forever.
        std::thread::spawn(move || {
            let limite = Instant::now() + PATIENCE;
            while is_mute(&*source) {
                if Instant::now() > limite || !source.alive() {
                    warn!("glisser X11 : la source n'a jamais dit sa place");
                    return;
                }
                std::thread::sleep(PAS);
            }
            source.send(&sorte, fd);
        });
    }

    fn drop_performed(&self) {
        self.source.drop_performed();
    }

    fn cancel(&self) {
        self.source.cancel();
    }

    fn finished(&self) {
        self.source.finished();
    }
}
