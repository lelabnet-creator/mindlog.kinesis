//! D-Bus without async: zbus has no blocking calls since its version 6. Each
//! call waits on its own thread; between two calls, a thread of zbus keeps
//! the connection alive, so one thread may listen while another asks.

use std::pin::Pin;

use futures_core::Stream;
use serde::Serialize;
use serde::de::DeserializeOwned;
use zbus::ObjectPath;
use zbus::names::{BusName, InterfaceName, MemberName};
use zbus::wire::DynamicDeserialize;
use zbus::{DynamicType, Error, Message, Result, Type, block_on};

#[derive(Clone)]
pub struct Connection(pub zbus::Connection);

impl Connection {
    pub fn system() -> Result<Self> {
        block_on(zbus::Connection::system()).map(Self)
    }

    pub fn session() -> Result<Self> {
        block_on(zbus::Connection::session()).map(Self)
    }
}

pub struct Proxy(zbus::Proxy<'static>);

impl Proxy {
    pub fn new<D, P, I>(bus: &Connection, service: D, chemin: P, interface: I) -> Result<Self>
    where
        D: TryInto<BusName<'static>, Error: Into<Error>>,
        P: TryInto<ObjectPath<'static>, Error: Into<Error>>,
        I: TryInto<InterfaceName<'static>, Error: Into<Error>>,
    {
        block_on(zbus::Proxy::new(&bus.0, service, chemin, interface)).map(Self)
    }

    pub fn path(&self) -> &ObjectPath<'static> {
        self.0.path()
    }

    pub fn call_method<'m, M, B>(&self, nom: M, corps: &B) -> Result<Message>
    where
        M: TryInto<MemberName<'m>, Error: Into<Error>>,
        B: Serialize + DynamicType,
    {
        block_on(self.0.call_method(nom, corps))
    }

    pub fn call<'m, M, B, R>(&self, nom: M, corps: &B) -> Result<R>
    where
        M: TryInto<MemberName<'m>, Error: Into<Error>>,
        B: Serialize + DynamicType,
        R: for<'d> DynamicDeserialize<'d>,
    {
        block_on(self.0.call(nom, corps))
    }

    pub fn get_property<T: DeserializeOwned + Type>(&self, nom: &str) -> Result<T> {
        block_on(self.0.get_property(nom))
    }

    pub fn receive_signal(
        &self,
        nom: &'static str,
    ) -> Result<Flux<zbus::proxy::SignalStream<'static>>> {
        block_on(self.0.receive_signal(nom)).map(Flux)
    }

    pub fn receive_all_signals(&self) -> Result<Flux<zbus::proxy::SignalStream<'static>>> {
        block_on(self.0.receive_all_signals()).map(Flux)
    }
}

/// What the bus announces, one message at a time.
pub struct Flux<S>(pub S);

impl<S: Stream + Unpin> Iterator for Flux<S> {
    type Item = S::Item;

    fn next(&mut self) -> Option<S::Item> {
        let flux = &mut self.0;
        block_on(std::future::poll_fn(move |cx| {
            Pin::new(&mut *flux).poll_next(cx)
        }))
    }
}
