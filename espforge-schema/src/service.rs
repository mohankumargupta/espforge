//! Service recipes declared in `services.schema.kdl`.

use crate::*;

/// The `service_recipe` child of a `# services` element: how to build a
/// service from one network provider, a config struct and positional
/// arguments, with no Rust file of its own.
///
/// A service is software over an interface, so it owns no pin. The recipe names
/// the attribute holding the network reference, the runtime feature to switch
/// on, the field type and its constructor, and one [`ServiceField`] or `arg`
/// per remaining attribute. Filling those slots is `espforge-elements`'s job,
/// and every rule that could make a slot unfillable is a load error here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecipe {
    /// The element's `attr` of `kind="ref"` that names the network provider
    /// the service rides on (`network`).
    pub network: String,
    /// The `espforge-runtime` feature the generated project names.
    pub feature: String,
    /// The `Services` field's Rust type.
    pub ty: String,
    /// The Rust path of the constructor, called with the stack, the config and
    /// every `arg` in declared order.
    pub new: String,
    /// The `static` storage type the constructor takes first, if the service
    /// owns mutable state (`espforge_runtime::HttpClientStorage`). The generated
    /// project declares one per service, so two services never share one buffer.
    pub storage: Option<String>,
    /// The config struct passed to `new`, built from the recipe's `field`s.
    /// `None` passes the `arg`s directly.
    pub config: Option<String>,
    /// Heap the service needs in `main.rs`, in bytes (`embedded-tls` scratch,
    /// record buffers).
    pub heap_bytes: Option<u32>,
    /// Whether the service needs the embassy runtime (the default).
    pub requires_embassy: bool,
    /// The config fields, in the order the config struct declares them.
    pub fields: Vec<ServiceField>,
    /// The attribute names passed to `new` after the config, in order.
    pub args: Vec<String>,
    /// Span of the `service_recipe` node in the schema text.
    pub span: Range<usize>,
}

/// One `field` of a [`ServiceRecipe`]: an attribute that becomes a named member
/// of the service's config struct.
///
/// `expr` is the Rust expression the value is written as, with the attribute's
/// own name standing for its literal (`"timeout_ms as u64"`). The checks are
/// data too: `min` is the buffer floor a protocol cannot work below, `range` a
/// numeric window, and `non_empty` a value that cannot be blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceField {
    /// The element attribute this field reads.
    pub name: String,
    /// The Rust expression template, or `None` for the literal alone.
    pub expr: Option<String>,
    /// The smallest value the field accepts, in bytes.
    pub min: Option<u32>,
    /// The inclusive numeric window the field accepts.
    pub range: Option<(u32, u32)>,
    /// Whether an empty string is refused.
    pub non_empty: bool,
    /// `const=#true`: the value parameterizes the recipe's Rust types
    /// (`HttpClientStorage::<2>`) instead of filling a config member.
    pub is_const: bool,
    /// Span of the `field` node in the schema text.
    pub span: Range<usize>,
}

/// Parse and validate the `service_recipe` child of a `# services` element.
///
/// A service is software over a network provider, so the recipe names that
/// provider's attribute, the runtime feature, the field type and constructor,
/// and one `field` or `arg` per remaining attribute. Every rule is checked
/// here, with the offending node's span, so a bad recipe is a load error.
pub(crate) fn parse_service_recipe(
    node: &KdlNode,
    tag: &str,
    section: &str,
    attrs: &[AttrDef],
    errors: &mut Vec<SchemaError>,
) -> Option<ServiceRecipe> {
    let span = node_range(node);

    if section != "services" {
        errors.push(err(
            span,
            "`service_recipe` is for services",
            "only an element in `# services` rides on a network provider",
        ));
        return None;
    }

    if !attrs
        .iter()
        .any(|attr| attr.name == "id" && attr.kind == AttrKind::Ident)
    {
        errors.push(err(
            span.clone(),
            format!("`service_recipe` element `{tag}` has no `id`"),
            "write `attr \"id\" kind=\"ident\" required=#true`",
        ));
    }

    for name in [
        "network",
        "feature",
        "type",
        "new",
        "storage",
        "config",
        "heap_bytes",
        "requires_embassy",
    ] {
        if children(node)
            .iter()
            .filter(|child| child.name().value() == name)
            .count()
            > 1
        {
            errors.push(err(
                node_range(node),
                format!("`{name}` given twice"),
                "keep one",
            ));
        }
    }

    let Some((network, network_span)) = child_string(node, "network", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `network`",
            "name the element's `ref` attribute, e.g. `network \"network\"`",
        ));
        return None;
    };
    if !attrs
        .iter()
        .any(|attr| attr.name == network && matches!(attr.kind, AttrKind::Ref { .. }))
    {
        errors.push(err(
            network_span,
            format!("`<{tag}>` has no ref attribute `{network}`"),
            "`network` must name the element's `$` reference attribute",
        ));
        return None;
    }

    let Some((feature, feature_span)) = child_string(node, "feature", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `feature`",
            "name the `espforge-runtime` feature, e.g. `feature \"ntp\"`",
        ));
        return None;
    };
    if feature.is_empty() {
        errors.push(err(
            feature_span,
            "`feature` is empty",
            "name the `espforge-runtime` feature",
        ));
        return None;
    }

    let Some((ty, ty_span)) = child_string(node, "type", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `type`",
            "name the field's Rust type, e.g. `type \"espforge_runtime::NtpClient\"`",
        ));
        return None;
    };
    if !is_rust_path(&ty) {
        errors.push(err(
            ty_span,
            "`type` must be a Rust path such as `espforge_runtime::NtpClient`",
            "segments are identifiers separated by `::`",
        ));
        return None;
    }

    let Some((new, new_span)) = child_string(node, "new", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `new`",
            "name the constructor, e.g. `new \"espforge_runtime::NtpClient::new\"`",
        ));
        return None;
    };
    if !is_rust_path(&new) {
        errors.push(err(
            new_span,
            "`new` must be a Rust path such as `espforge_runtime::NtpClient::new`",
            "segments are identifiers separated by `::`",
        ));
        return None;
    }

    let storage = match child_string(node, "storage", errors) {
        Some((storage, storage_span)) => {
            if !is_rust_path(&storage) {
                errors.push(err(
                    storage_span,
                    "`storage` must be a Rust path such as `espforge_runtime::HttpClientStorage`",
                    "segments are identifiers separated by `::`",
                ));
                return None;
            }
            Some((storage, storage_span))
        }
        None => None,
    };

    let config = match child_string(node, "config", errors) {
        Some((config, config_span)) => {
            if !is_rust_path(&config) {
                errors.push(err(
                    config_span,
                    "`config` must be a Rust path such as `espforge_runtime::NtpConfig`",
                    "segments are identifiers separated by `::`",
                ));
                return None;
            }
            Some((config, config_span))
        }
        None => None,
    };

    let heap_bytes = match children(node)
        .iter()
        .find(|child| child.name().value() == "heap_bytes")
    {
        Some(child) => match positional_u32(child, errors) {
            Some(0) => {
                errors.push(err(
                    node_range(child),
                    "`heap_bytes` must be positive",
                    "give the number of bytes the service needs",
                ));
                None
            }
            bytes => bytes,
        },
        None => None,
    };

    let requires_embassy = child_flag(node, "requires_embassy", true, errors);

    let mut fields: Vec<ServiceField> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    for child in children(node) {
        match child.name().value() {
            // The scalars were collected above, by name.
            "network" | "feature" | "type" | "new" | "storage" | "config" | "heap_bytes"
            | "requires_embassy" => {}
            "field" => parse_service_field(child, tag, attrs, &mut fields, errors),
            "arg" => {
                let mut names = positional_strings(child, errors);
                if names.is_empty() {
                    errors.push(err(
                        node_range(child),
                        "`arg` has no name",
                        "write `arg \"attr\"`",
                    ));
                    continue;
                }
                let (name, name_span) = names.remove(0);
                if args.contains(&name) {
                    errors.push(err(
                        name_span,
                        format!("duplicate `arg` `{name}`"),
                        "each argument is declared once",
                    ));
                } else if !attrs.iter().any(|attr| attr.name == name) {
                    errors.push(err(
                        name_span,
                        format!("`<{tag}>` has no attribute `{name}`"),
                        "an `arg` reads one of the element's own attributes",
                    ));
                } else {
                    args.push(name);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `service_recipe` of `{tag}`"),
                "expected network, feature, type, new, storage, config, heap_bytes, \
                 requires_embassy, field or arg",
            )),
        }
    }

    // One `const` field per recipe: it names the `::<value>` the recipe's
    // types take, so a second one would have nowhere to go.
    let consts: Vec<&ServiceField> = fields.iter().filter(|field| field.is_const).collect();
    for field in consts.iter().skip(1) {
        errors.push(err(
            field.span.clone(),
            "more than one `const` field",
            "a recipe parameterizes its Rust types with one value",
        ));
    }

    // A slot per attribute, and no attribute without a slot: a service recipe
    // that reads an attribute nowhere is a mistake, not a fixed value.
    for attr in attrs {
        if attr.name == "id" || attr.name == network {
            continue;
        }
        if !fields.iter().any(|field| field.name == attr.name) && !args.contains(&attr.name) {
            errors.push(err(
                attr.span.clone(),
                format!(
                    "`{tag}.{}` has no `field` or `arg` in `service_recipe`",
                    attr.name
                ),
                "a service recipe names every attribute except `id` and its `network`",
            ));
        }
    }

    // Every template must parse now, so emission cannot fail on schema text.
    let const_default = consts.first().and_then(|field| {
        attrs
            .iter()
            .find(|attr| attr.name == field.name)
            .and_then(|attr| attr.default.as_deref())
    });
    if let Err(error) = RustType::parse(&generic(&ty, const_default)) {
        errors.push(err(
            ty_span,
            format!("`type` is not a Rust type: {error}"),
            "write a Rust type such as `espforge_runtime::NtpClient`",
        ));
    }
    if let Err(error) = RustPath::parse(&generic_path(&new, const_default)) {
        errors.push(err(
            new_span,
            format!("`new` is not a Rust path: {error}"),
            "write a Rust path such as `espforge_runtime::NtpClient::new`",
        ));
    }
    if let Some((text, span)) = &storage
        && let Err(error) = RustType::parse(&generic(text, const_default))
    {
        errors.push(err(
            span.clone(),
            format!("`storage` is not a Rust type: {error}"),
            "write a Rust type such as `espforge_runtime::HttpClientStorage`",
        ));
    }
    if let Some((text, span)) = &config
        && let Err(error) = RustType::parse(text)
    {
        errors.push(err(
            span.clone(),
            format!("`config` is not a Rust type: {error}"),
            "write a Rust type such as `espforge_runtime::NtpConfig`",
        ));
    }
    for field in fields.iter().filter(|field| !field.is_const) {
        let Some(attr) = attrs.iter().find(|attr| attr.name == field.name) else {
            continue;
        };
        let Some(default) = &attr.default else {
            continue;
        };
        if let Err(message) = literal(default, &attr.kind) {
            errors.push(err(
                field.span.clone(),
                format!(
                    "the default `{default}` of `<{tag}>` attribute `{}` is not a Rust literal: {message}",
                    field.name
                ),
                "use a default the recipe's literal accepts",
            ));
        }
    }
    for name in &args {
        let Some(attr) = attrs.iter().find(|attr| attr.name == *name) else {
            continue;
        };
        let Some(default) = &attr.default else {
            continue;
        };
        if let Err(message) = literal(default, &attr.kind) {
            errors.push(err(
                attr.span.clone(),
                format!(
                    "the default `{default}` of `<{tag}>` attribute `{name}` is not a Rust literal: {message}"
                ),
                "use a default the recipe's literal accepts",
            ));
        }
    }

    Some(ServiceRecipe {
        network,
        feature,
        ty,
        new,
        storage: storage.map(|(text, _)| text),
        config: config.map(|(text, _)| text),
        heap_bytes,
        requires_embassy,
        fields,
        args,
        span,
    })
}

/// Parse and validate one `field` of a [`ServiceRecipe`].
fn parse_service_field(
    node: &KdlNode,
    tag: &str,
    attrs: &[AttrDef],
    fields: &mut Vec<ServiceField>,
    errors: &mut Vec<SchemaError>,
) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(span, "`field` has no name", "write `field \"attr\"`"));
        return;
    }
    let (name, name_span) = names.remove(0);
    if fields.iter().any(|field| field.name == name) {
        errors.push(err(
            name_span,
            format!("duplicate `field` `{name}`"),
            "each config field is declared once",
        ));
        return;
    }
    let Some(declared) = attrs.iter().find(|attr| attr.name == name) else {
        errors.push(err(
            name_span,
            format!("`<{tag}>` has no attribute `{name}`"),
            "a `field` reads one of the element's own attributes",
        ));
        return;
    };

    let expr = prop(node, "as", errors).map(|(expr, expr_span)| {
        if let Err(error) = ServiceExprTemplate::parse(&expr, &name) {
            errors.push(err(
                expr_span,
                format!("`as=\"{expr}\"` is not a Rust expression: {error}"),
                "write a Rust expression such as `timeout_ms as u64`",
            ));
        }
        expr
    });
    let min = prop_u32(node, "min", errors);
    let range = match prop(node, "range", errors) {
        Some((text, range_span)) => match parse_range(&text) {
            Some((low, high)) if low <= high => Some((low, high)),
            _ => {
                errors.push(err(
                    range_span,
                    format!("range `{text}` is not `low..=high`"),
                    "write two unsigned integers separated by `..=`, as in `range=\"1..=65535\"`",
                ));
                None
            }
        },
        None => None,
    };
    let non_empty = prop_flag(node, "non_empty");
    let is_const = prop_flag(node, "const");

    if is_const {
        if expr.is_some() {
            errors.push(err(
                span.clone(),
                format!("`const` field `{name}` has an `as=`"),
                "a `const` value is not written into the config, so it has no expression",
            ));
        }
        if declared.kind != AttrKind::U32 {
            errors.push(err(
                span.clone(),
                format!(
                    "`const` needs a `u32` attribute, but `{tag}.{name}` is {}",
                    declared.kind.display()
                ),
                "declare the attribute `kind=\"u32\"`",
            ));
        }
        if declared.default.is_none() {
            errors.push(err(
                span.clone(),
                format!("`const` field `{name}` needs a `default`"),
                "a project that omits the attribute still needs a value",
            ));
        }
    }

    for child in children(node) {
        errors.push(err(
            node_range(child),
            format!(
                "unknown node `{}` in `field` `{name}`",
                child.name().value()
            ),
            "a `field` is a name plus `as=`, `min=`, `range=`, `non_empty=` and \
             `const=` properties",
        ));
    }

    fields.push(ServiceField {
        name,
        expr,
        min,
        range,
        non_empty,
        is_const,
        span,
    });
}

/// A boolean property like `non_empty=#true`; absent means false.
fn prop_flag(node: &KdlNode, key: &str) -> bool {
    node.entries()
        .iter()
        .filter(|entry| entry.name().is_some_and(|name| name.value() == key))
        .any(|entry| entry.value().as_bool() != Some(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only_message(src: &str) -> String {
        let errors = crate::load(src).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        errors[0].message.clone()
    }

    /// A provider and a client whose slot count is a `const` field.
    const SERVICE_RECIPE: &str = r##"
section "services" { summary "s"; description "d" }
element "station" section="services" {
    summary "A provider"
    provides "network"
    attr "id" kind="ident" required=#true
    example "minimal" #"<station id="home" />"#
}
element "client" section="services" {
    summary "A client"
    attr "id" kind="ident" required=#true
    attr "network" kind="ref" to="network" required=#true
    attr "connections" kind="u32" default="1"
    service_recipe {
        network "network"
        feature "http-client"
        type "espforge_runtime::HttpClient"
        new "espforge_runtime::HttpClient::new_in"
        storage "espforge_runtime::HttpClientStorage"
        config "espforge_runtime::HttpClientConfig"
        field "connections" const=#true range="1..=4"
    }
    example "minimal" #"<client id="c" network="$home" />"#
}
"##;

    #[test]
    fn a_const_field_parameterizes_the_recipe() {
        let schema = load(SERVICE_RECIPE).unwrap();
        let recipe = schema
            .element("client")
            .unwrap()
            .service_recipe
            .as_ref()
            .unwrap();
        assert_eq!(recipe.fields.len(), 1);
        assert!(recipe.fields[0].is_const);
        assert_eq!(recipe.fields[0].range, Some((1, 4)));
        assert_eq!(
            recipe.storage.as_deref(),
            Some("espforge_runtime::HttpClientStorage")
        );
    }

    #[test]
    fn a_bad_service_expression_is_a_load_error() {
        let src = SERVICE_RECIPE.replace(
            "field \"connections\" const=#true range=\"1..=4\"",
            "field \"connections\" as=\"connections +\"",
        );
        let message = only_message(&src);
        assert!(message.contains("is not a Rust expression"), "{message}");
    }

    #[test]
    fn a_service_type_the_schema_cannot_parse_is_a_load_error() {
        let src = SERVICE_RECIPE.replace(
            "type \"espforge_runtime::HttpClient\"",
            "type \"espforge_runtime::fn\"",
        );
        let message = only_message(&src);
        assert!(message.contains("`type` is not a Rust type"), "{message}");
    }

    #[test]
    fn a_const_field_needs_a_u32_attribute_with_a_default_and_no_expression() {
        let src = SERVICE_RECIPE.replace(
            "attr \"connections\" kind=\"u32\" default=\"1\"",
            "attr \"connections\" kind=\"str\" default=\"1\"",
        );
        assert_eq!(
            only_message(&src),
            "`const` needs a `u32` attribute, but `client.connections` is string"
        );

        let src = SERVICE_RECIPE.replace(
            "attr \"connections\" kind=\"u32\" default=\"1\"",
            "attr \"connections\" kind=\"u32\"",
        );
        assert_eq!(
            only_message(&src),
            "`const` field `connections` needs a `default`"
        );

        let src = SERVICE_RECIPE.replace(
            "field \"connections\" const=#true",
            "field \"connections\" const=#true as=\"connections\"",
        );
        assert_eq!(
            only_message(&src),
            "`const` field `connections` has an `as=`"
        );
    }

    #[test]
    fn a_recipe_has_one_const_field() {
        let src = SERVICE_RECIPE
            .replace(
                "    attr \"connections\" kind=\"u32\" default=\"1\"\n",
                "    attr \"connections\" kind=\"u32\" default=\"1\"\n    attr \"slots\" kind=\"u32\" default=\"1\"\n",
            )
            .replace(
                "        field \"connections\" const=#true range=\"1..=4\"\n",
                "        field \"connections\" const=#true range=\"1..=4\"\n        field \"slots\" const=#true\n",
            );
        assert_eq!(only_message(&src), "more than one `const` field");
    }
}
