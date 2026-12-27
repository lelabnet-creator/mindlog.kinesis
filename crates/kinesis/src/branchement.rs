//! The screens that come and go (QUO-23): the kernel announces them itself,
//! on the socket udev listens to. Nothing else is asked of the system.

use std::mem::MaybeUninit;

use anyhow::{Context, Result};
use rustix::io::Errno;
use rustix::net::netlink::{KOBJECT_UEVENT, SocketAddrNetlink};
use rustix::net::{self, AddressFamily, RecvFlags, SocketFlags, SocketType};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use tracing::info;

use crate::etat::Kinesis;

/// The group of the messages the kernel writes; udev writes in another one.
const DU_NOYAU: u32 = 1;

/// Watches the cables of the screens.
pub fn watch_screens(boucle: &LoopHandle<'static, Kinesis>) -> Result<()> {
    let prise = net::socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        Some(KOBJECT_UEVENT),
    )
    .context("annonces du noyau")?;
    net::bind(&prise, &SocketAddrNetlink::new(0, DU_NOYAU)).context("annonces du noyau")?;
    let source = Generic::new(prise, Interest::READ, Mode::Level);
    boucle
        .insert_source(source, |_, prise, kinesis| {
            let mut tampon = [MaybeUninit::uninit(); 8192];
            let mut change = false;
            loop {
                match net::recv(&*prise, &mut tampon, RecvFlags::empty()) {
                    Ok(((message, _), _)) => change |= is_hotplug(message),
                    Err(Errno::INTR) => {}
                    // Some were lost: one of ours may have been among them.
                    Err(Errno::NOBUFS) => change = true,
                    Err(_) => break,
                }
            }
            if change {
                info!("branchement d'écran annoncé");
                kinesis.recheck_screens(true);
            }
            Ok(PostAction::Continue)
        })
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// True for the message of a cable plugged in, or pulled.
fn is_hotplug(message: &[u8]) -> bool {
    let dit = |champ: &[u8]| message.split(|octet| *octet == 0).any(|un| un == champ);
    dit(b"SUBSYSTEM=drm") && dit(b"HOTPLUG=1")
}

#[cfg(test)]
mod tests {
    use super::is_hotplug;

    #[test]
    fn only_a_cable_counts() {
        let carte = b"change@/devices/card0\0ACTION=change\0SUBSYSTEM=drm\0HOTPLUG=1\0SEQNUM=4\0";
        assert!(is_hotplug(carte));
        assert!(!is_hotplug(
            b"add@/x\0ACTION=add\0SUBSYSTEM=input\0HOTPLUG=1\0"
        ));
        assert!(!is_hotplug(b"change@/x\0SUBSYSTEM=drm\0LEASE=1\0"));
        assert!(!is_hotplug(b""));
    }
}
