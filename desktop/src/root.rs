//! A Rust-only root for launches carrying an account route or a session.
//! NSH makes root props before a reactive owner exists. Only the mounted
//! component can provide context to the application it creates.
use nsh_core::element::{
    AnyElement, AnyValue, Children, Component, IntoElement, NoEvent, PropError, PropSpec, Props,
    Root, Scope, Slot, TsTypes,
};
use std::sync::Arc;

/// Build a desktop root whose setup runs inside the app's owner.
pub fn root_with<C: Component>(setup: impl Fn() -> C::Props + Send + Sync + 'static) -> Root {
    let factory = Factory(Some(Arc::new(move || C::element(setup()).into_element())));
    Root::new::<Mounted>(move || factory.clone())
}

struct Mounted;

impl Component for Mounted {
    type Props = Factory;
    type Event = NoEvent;

    fn view(factory: Factory, _: Scope<NoEvent>) -> impl IntoElement {
        factory.0.expect("mpx desktop factory")()
    }
}

#[derive(Clone)]
struct Factory(Option<Arc<dyn Fn() -> AnyElement + Send + Sync>>);

impl PartialEq for Factory {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

// The launch data stays in the native closure. Expose no script properties.
impl Props for Factory {
    fn initial() -> Self {
        Self(None)
    }
    fn spec(_: &mut TsTypes) -> Vec<PropSpec> {
        Vec::new()
    }
    fn set(&mut self, _: &str, _: Option<AnyValue>) -> Result<bool, PropError> {
        Ok(false)
    }
    fn set_slot(&mut self, _: &str, _: Option<Slot>) -> bool {
        false
    }
    fn set_children(&mut self, _: Children) -> bool {
        false
    }
}
