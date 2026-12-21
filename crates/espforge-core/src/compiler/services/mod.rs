//! Elements that live in `# services`: software over an interface.
//!
//! A service claims no pin. It refers *down* to a service that provides the
//! interface it rides on — today a `<wifi_station>` and its embassy-net stack,
//! declared by `provides "network"` rather than by the tag.
//!
//! A service is data as much as a device is: its type, its constructor, its
//! config fields and its feature all come from a `service_recipe` in
//! `services.schema.kdl`, so adding one edits the runtime and the schema, never
//! this crate. [`recipe`] is the interpreter; the wording of the diagnostics it
//! can report lives here, so every service says "unknown network" the same way,
//! and an attribute problem goes through [`crate::compiler::wording`].

pub mod recipe;
pub mod wifi_station;

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;

use crate::compiler::context::{LowerCx, Reported};
use crate::compiler::records::Ident;

/// The value span of one attribute on `node`, or the node itself.
pub(crate) fn span_of(node: &ParsedNode<'_>, attr: &str) -> std::ops::Range<usize> {
    crate::parse::attr_val_span(node, attr)
}

/// An id that cannot become a Rust identifier.
pub(crate) fn invalid_id(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
) -> Reported {
    cx.report(
        codes::SERVICE_INVALID,
        node_span(node),
        format!("invalid {tag}"),
        format!(
            "<{tag} id=\"{}\">: the id must become a Rust identifier \
             (letters, digits, `_`; not starting with a digit)",
            id.raw
        ),
    )
}

/// A `network=` reference that names no provider service.
pub(crate) fn unknown_network(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    network: &Ident,
) -> Reported {
    cx.report(
        codes::SERVICE_UNKNOWN_NETWORK,
        node_span(node),
        "unknown network interface",
        format!(
            "<{tag} id=\"{}\"> refers to `{}`, which provides no network interface in `# services`",
            id.raw, network.raw
        ),
    )
}

/// A buffer below the minimum the protocol needs.
pub(crate) fn buffer_too_small(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    attr: &str,
    value: u32,
    minimum: u32,
) -> Reported {
    cx.report(
        codes::SERVICE_BUFFER_TOO_SMALL,
        node_span(node),
        "buffer too small",
        format!(
            "<{tag} id=\"{}\"> {attr}=\"{value}\" is below the minimum of {minimum} bytes",
            id.raw
        ),
    )
}
