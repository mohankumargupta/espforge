//! Generic service lowering: one interpreter for every `service_recipe`.
//!
//! A `<http_client>` and a `<ntp>` differ only in data the schema already
//! carries: the network reference, the runtime feature, the constructor and the
//! values its config takes. [`ServiceRecipeElement`] reads that data and
//! follows the same steps the hand-written service elements did. It knows no
//! tag.
//!
//! The typed, schema-generated `Attrs` readers used to own presence and kind;
//! [`crate::compiler::dynamic_attrs::coerce`] now does, and returns the typed values this
//! interpreter reads, so a spelling is parsed once rather than per field.

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;
use crate::schema::AttrKind;

use crate::compiler::context::{LowerCx, Reported, Section, is_rust_ident};
use crate::compiler::core::Runtime;
use crate::compiler::records::{BusMode, Ident, ProtocolService, Service};
use crate::compiler::services::{buffer_too_small, invalid_id, span_of, unknown_network};
use crate::compiler::wording::attribute_problem;

/// The interpreter for one schema element that declares a `service_recipe`.
///
/// It stores the tag, not the element: the element belongs to the session that
/// composed the schema and is looked up through the lowering context, so two
/// sessions can own two different definitions of the same tag.
pub struct ServiceRecipeElement {
    tag: String,
}

impl ServiceRecipeElement {
    /// An interpreter over the element `tag`, which must declare a
    /// `service_recipe`.
    pub fn new(tag: impl Into<String>) -> Self {
        Self { tag: tag.into() }
    }
}

impl ServiceRecipeElement {
    pub(crate) fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s crate::schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let tag = self.tag.as_str();
        let Some(recipe) = definition.service_recipe.as_ref() else {
            return Err(cx.internal(
                node_span(node),
                format!("`<{tag}>` is not a service recipe"),
            ));
        };

        // 1. one coercion pass: presence, kind and allowed values, with the
        // schema's defaults filled in.
        let values = crate::compiler::dynamic_attrs::coerce(definition, node).map_err(|issue| {
            attribute_problem(cx, node, tag, definition, |_| codes::SERVICE_INVALID, issue)
        })?;

        // 2. the id must become a Rust identifier.
        let id = cx.checked_ident(node, Section::Services)?;
        if !is_rust_ident(&id.rust_name()) {
            return Err(invalid_id(cx, node, tag, &id));
        }

        // 3. a service rides on the async stack, so the embassy runtime.
        if recipe.requires_embassy && cx.runtime() != Runtime::Embassy {
            return Err(cx.report(
                codes::SERVICE_REQUIRES_EMBASSY,
                node_span(node),
                format!("{tag} requires embassy"),
                format!(
                    "<{tag} id=\"{}\"> needs the embassy runtime; change \
                     <runtime type=\"..\" /> to embassy",
                    id.raw
                ),
            ));
        }

        // 4. the network service, read as a `$` reference.
        let network_attr = recipe.network.as_str();
        let Some(reference) = values.reference(network_attr) else {
            return Err(attribute_problem(
                cx,
                node,
                tag,
                definition,
                |_| codes::SERVICE_INVALID,
                crate::compiler::dynamic_attrs::Issue::Missing { attr: network_attr },
            ));
        };
        let network = Ident::new(reference.name, reference.span.start..reference.span.end);
        let interfaces = interfaces_of(definition, network_attr);
        if !interfaces
            .iter()
            .any(|interface| cx.has_provider(interface, network.as_str()))
        {
            return Err(unknown_network(cx, node, tag, &id, &network));
        }

        // 5. the values, with the floors and windows the recipe states.
        for field in &recipe.fields {
            if kind_of(definition, &field.name).is_none() {
                return Err(cx.internal(
                    node_span(node),
                    format!("`<{tag}>` field `{}` is not an attribute", field.name),
                ));
            }
            let value = values.spelling(&field.name);

            if field.non_empty && value.is_empty() {
                return Err(cx.report(
                    codes::SERVICE_INVALID,
                    span_of(node, &field.name),
                    format!("invalid {tag} {}", field.name),
                    format!(
                        "<{tag} id=\"{}\"> {}=\"\" must not be empty",
                        id.raw, field.name
                    ),
                ));
            }
            if let Some(minimum) = field.min
                && let Some(number) = number_of(&value)
                && number < minimum
            {
                return Err(buffer_too_small(
                    cx,
                    node,
                    tag,
                    &id,
                    &field.name,
                    number,
                    minimum,
                ));
            }
            if let Some((low, high)) = field.range
                && let Some(number) = number_of(&value)
                && !(low..=high).contains(&number)
            {
                return Err(cx.report(
                    codes::SERVICE_INVALID,
                    span_of(node, &field.name),
                    format!("invalid {tag} {}", field.name),
                    format!(
                        "<{tag} id=\"{}\"> {}=\"{number}\" must be in {low}..={high}",
                        id.raw, field.name
                    ),
                ));
            }

            // A `const` field parameterizes the recipe's Rust types instead
            // of becoming a config member, so it needs no further reading
            // here: the value is in `attrs`.
        }

        // 6. TLS is fail-closed. A recipe that declares `tls_policy
        //    "unverified-only"` has no trust store, so `embedded-tls` runs every
        //    handshake through `UnsecureProvider` whatever the flag says: a
        //    project that did not opt in would look secure and not be. Until
        //    verification exists, refuse it; `insecure="true"` stays a warning,
        //    because a development board is a legitimate use.
        if let Some(crate::schema::TlsPolicy::UnverifiedOnly) = recipe.tls_policy {
            if values.flag("insecure") != Some(true) {
                return Err(cx.report(
                    codes::SERVICE_TLS_UNVERIFIED,
                    span_of(node, "insecure"),
                    "TLS certificate verification is not implemented",
                    format!(
                        "<{tag} id=\"{}\"> cannot verify the server certificate; set \
                         insecure=\"true\" to accept an unverified connection (development \
                         only)",
                        id.raw
                    ),
                ));
            }
            cx.warn(
                codes::SERVICE_INSECURE_WARNING,
                span_of(node, "insecure"),
                "insecure TLS verification enabled",
                "server certificates will not be validated",
            );
        }

        // 7. the arguments after the config are attributes too: the recipe
        // names them, and their values are already in `attrs`.

        // The coerced values, owned and located: emission reads them instead
        // of the node, so a config hole it cannot fill stays a located
        // diagnostic.
        let attrs = definition
            .attrs
            .iter()
            .filter_map(|attr| {
                values
                    .owned(&attr.name)
                    .map(|value| (attr.name.clone(), value))
            })
            .collect();
        let mode = if cx.runtime() == Runtime::Embassy {
            BusMode::Async
        } else {
            BusMode::Blocking
        };
        cx.push_service(Service::Protocol(ProtocolService {
            id,
            tag: tag.to_string(),
            network,
            provides: definition.provides.clone().into_iter().collect(),
            mode,
            feature: recipe.feature.clone(),
            heap_bytes: recipe.heap_bytes,
            attrs,
            manifest: definition.source.clone(),
        }));
        Ok(())
    }
}

/// The interfaces the `network` attribute's `to=` names.
///
/// A service element's reference attribute says which interface it rides on
/// (`to="network"`), not which tag provides it: the lowering context answers by
/// the provider's own `provides` declaration, so a second provider needs no
/// change here.
fn interfaces_of<'a>(element: &'a crate::schema::Element, attr: &str) -> &'a [String] {
    element
        .attrs
        .iter()
        .find(|declared| declared.name == attr)
        .and_then(|declared| match &declared.kind {
            AttrKind::Ref { to } => Some(to.as_slice()),
            _ => None,
        })
        .unwrap_or(&[])
}

/// The kind the schema declares for `name`.
fn kind_of<'a>(element: &'a crate::schema::Element, name: &str) -> Option<&'a AttrKind> {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .map(|attr| &attr.kind)
}

/// A numeric attribute value, if it is one.
fn number_of(value: &str) -> Option<u32> {
    value.parse().ok()
}
