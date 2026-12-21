//! Elements that live in `# devices`: drivers for a specific part.
//!
//! A device binds *down* to the `i2c`/`spi` peripheral it drives
//! (`bus="$i2c0"`) and, for its auxiliary control lines, to `<gpio>`
//! peripherals. It carries its own `address` or `cs`; it never names a bus pin
//! directly. A UART device has no emitter, so a recipe that declares one is
//! refused at lowering instead of reaching emission. The shared wording of its
//! diagnostics lives in [`crate::compiler::wording`], so a driver's lowering differs only
//! in the data its recipe carries.
//!
//! The drivers are blocking-only: a display or sensor declared under the
//! embassy runtime is refused with [`requires_blocking`] rather than producing
//! code that cannot compile.

pub mod pin;
pub mod recipe;

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;
use std::ops::Range;

use crate::pins::Direction;
use crate::compiler::context::{LowerCx, Reported};
use crate::compiler::records::Ident;

/// The value span of one attribute on `node`, or the node itself.
pub(crate) fn span_of(node: &ParsedNode<'_>, attr: &str) -> Range<usize> {
    // (the value span: an auxiliary pin reference is wrong at its value)
    crate::parse::attr_val_span(node, attr)
}

/// A device id that cannot become a Rust identifier.
pub(crate) fn invalid_id(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
) -> Reported {
    cx.report(
        codes::DEVICE_INVALID_ID,
        node_span(node),
        "invalid device id",
        format!(
            "<{tag} id=\"{}\">: the id must be a valid Rust identifier \
             (letters, digits, `_`; not starting with a digit)",
            id.raw
        ),
    )
}

/// An auxiliary pin reference to a `<gpio>` that does not exist.
pub(crate) fn unknown_gpio(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    attr: &str,
    name: &str,
) -> Reported {
    cx.report(
        codes::DEVICE_UNKNOWN_GPIO,
        span_of(node, attr),
        "unknown gpio",
        format!(
            "<{tag} id=\"{}\"> refers to `{name}`, which is not a <gpio> in `# peripherals`",
            id.raw
        ),
    )
}

/// A device auxiliary pin on a GPIO declared as the other direction.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrong_direction(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    attr: &str,
    name: &str,
    wanted: Direction,
    found: Direction,
) -> Reported {
    let found = match found {
        Direction::Input => "input",
        Direction::Output => "output",
        Direction::Bidirectional => "bidirectional",
    };
    let wanted = match wanted {
        Direction::Input => "input",
        Direction::Output => "output",
        Direction::Bidirectional => "bidirectional",
    };
    cx.report(
        codes::DEVICE_WRONG_DIRECTION,
        span_of(node, attr),
        "wrong gpio direction",
        format!(
            "<{tag} id=\"{}\"> needs an {wanted} pin, but `{name}` has direction=\"{found}\"",
            id.raw
        ),
    )
}
