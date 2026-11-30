//! What Python definitions expose to users: typer/click commands, FastAPI-style routes and
//! pydantic `BaseSettings` fields (as environment variables).

use crate::facts::{Facts, Symbol};
use crate::lang::{Exposure, ExposureKind, ParamKind, Signature, SymbolKind};

const ROUTE_METHODS: &[&str] = &["get", "post", "put", "patch", "delete", "head", "options"];
const SETTINGS_BASES: &[&str] = &["BaseSettings"];
/// Parameters injected by frameworks rather than passed by users.
const IMPLICIT_PARAMS: &[&str] = &["self", "cls", "ctx", "context"];

/// Exposure of `sym`, if it is a command, route or settings field.
pub fn exposure(facts: &Facts, sym: u32) -> Option<Exposure> {
    let symbol = facts.symbols.get(sym as usize)?;
    match symbol.kind {
        SymbolKind::Function | SymbolKind::Method => callable_exposure(symbol),
        SymbolKind::Variable => setting(facts, symbol),
        _ => None,
    }
}

fn callable_exposure(symbol: &Symbol) -> Option<Exposure> {
    let signature = symbol.signature.as_ref()?;
    signature.decorators.iter().find_map(|decorator| {
        let (callee, args) = split_call(decorator);
        let method = callee.rsplit('.').next().unwrap_or(callee);
        if method == "command" {
            let name = keyword_string(args, "name")
                .or_else(|| first_string(args))
                .unwrap_or_else(|| symbol.name.replace('_', "-"));
            return Some(Exposure {
                kind: ExposureKind::Command,
                name,
                options: options(signature),
                default: None,
            });
        }
        let path = first_string(args).filter(|p| p.is_empty() || p.starts_with('/'))?;
        let path = if path.is_empty() {
            "/".to_string()
        } else {
            path
        };
        ROUTE_METHODS.contains(&method).then(|| Exposure {
            kind: ExposureKind::Route,
            name: format!("{} {path}", method.to_ascii_uppercase()),
            options: Vec::new(),
            default: None,
        })
    })
}

/// `--kebab-case` options for parameters with defaults, `<name>` arguments for the rest.
fn options(signature: &Signature) -> Vec<String> {
    let params = signature
        .params
        .iter()
        .filter(|p| !IMPLICIT_PARAMS.contains(&p.name.as_str()));
    let params =
        params.filter(|p| !matches!(p.kind, ParamKind::VarPositional | ParamKind::VarKeyword));
    params
        .map(|p| match p.default {
            Some(_) => format!("--{}", p.name.replace('_', "-")),
            None => format!("<{}>", p.name),
        })
        .collect()
}

/// A field of a `BaseSettings` class, named as its environment variable.
fn setting(facts: &Facts, symbol: &Symbol) -> Option<Exposure> {
    let class = &facts.symbols[symbol.parent? as usize];
    let bases = &class.signature.as_ref()?.bases;
    let is_settings = bases
        .iter()
        .any(|b| SETTINGS_BASES.iter().any(|s| b.ends_with(s)));
    if !is_settings || symbol.name == "model_config" || symbol.name.starts_with('_') {
        return None;
    }
    let prefix = env_prefix(facts, class).unwrap_or_default();
    Some(Exposure {
        kind: ExposureKind::Setting,
        name: format!("{prefix}{}", symbol.name.to_ascii_uppercase()),
        options: Vec::new(),
        default: symbol.signature.as_ref().and_then(|s| s.value.clone()),
    })
}

/// `env_prefix` from `model_config = SettingsConfigDict(env_prefix=...)` (pydantic v2) or a
/// nested `class Config: env_prefix = ...` (v1).
fn env_prefix(facts: &Facts, class: &Symbol) -> Option<String> {
    let class_index = facts.symbols.iter().position(|s| std::ptr::eq(s, class))? as u32;
    let members = facts
        .symbols
        .iter()
        .filter(|s| s.parent == Some(class_index));
    for member in members {
        let value = member.signature.as_ref().and_then(|s| s.value.as_deref());
        if member.name == "model_config"
            && let Some(prefix) = value.and_then(|v| keyword_string(v, "env_prefix"))
        {
            return Some(prefix);
        }
        if member.name == "Config" {
            let config_index = facts.symbols.iter().position(|s| std::ptr::eq(s, member))? as u32;
            let nested = facts
                .symbols
                .iter()
                .filter(|s| s.parent == Some(config_index));
            let prefix = nested
                .filter(|s| s.name == "env_prefix")
                .find_map(|s| s.signature.as_ref()?.value.as_deref().and_then(unquote));
            if prefix.is_some() {
                return prefix;
            }
        }
    }
    None
}

/// `app.command(name="x")` -> (`app.command`, `name="x"`).
fn split_call(text: &str) -> (&str, &str) {
    match text.split_once('(') {
        Some((callee, rest)) => (callee.trim(), rest.trim_end_matches(')')),
        None => (text.trim(), ""),
    }
}

fn keyword_string(args: &str, keyword: &str) -> Option<String> {
    let start = args.find(&format!("{keyword}="))? + keyword.len() + 1;
    unquote(args[start..].split(',').next()?.trim())
}

fn first_string(args: &str) -> Option<String> {
    let first = args.split(',').next()?.trim();
    unquote(first)
}

fn unquote(text: &str) -> Option<String> {
    let text = text.trim();
    let quote = text.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let inner = text.strip_prefix(quote)?;
    Some(inner[..inner.find(quote)?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::normalize;
    use crate::lang::Language;
    use crate::lang::python::Python;

    fn exposures(source: &str) -> Vec<Exposure> {
        let facts = normalize(
            Python::new().extract(source.as_bytes()).unwrap(),
            source.as_bytes(),
        );
        (0..facts.symbols.len() as u32)
            .filter_map(|i| exposure(&facts, i))
            .collect()
    }

    #[test]
    fn typer_commands_with_options() {
        let found = exposures(
            "@app.command(name=\"init-db\")\ndef handle_init_db() -> None:\n    pass\n\n\
             @app.command()\ndef run_it(path, use_db: bool = False, ctx=None):\n    pass\n",
        );
        assert_eq!(found[0].name, "init-db");
        assert_eq!(found[1].name, "run-it");
        assert_eq!(found[1].options, vec!["<path>", "--use-db"]);
    }

    #[test]
    fn routes() {
        let found = exposures("@router.get(\"/v2/items\")\nasync def items():\n    pass\n");
        assert_eq!(found[0].kind, ExposureKind::Route);
        assert_eq!(found[0].name, "GET /v2/items");
    }

    #[test]
    fn settings_fields_as_environment_variables() {
        let found = exposures(
            "class DbSettings(BaseSettings):\n    model_config = SettingsConfigDict(\n        \
             env_prefix=\"EMBEDDINGS_DB_\", env_file=\".envrc\"\n    )\n\n    \
             url: str = \"postgresql://x\"\n    ef_search: int = Field(default=100)\n",
        );
        let names: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|e| (e.name.as_str(), e.default.as_deref()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("EMBEDDINGS_DB_URL", Some("\"postgresql://x\"")),
                ("EMBEDDINGS_DB_EF_SEARCH", Some("Field(default=100)")),
            ]
        );
    }
}
