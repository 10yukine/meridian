//! Physical game areas share one logical module scope; compiler and source tools use this list.
use crate::catalog::Catalog;
use std::{fs, path::Path};

pub(crate) const INCLUDE: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/game_modules.rs\"));";

pub(crate) fn declarations(game: &Path) -> Result<String, String> {
    horizon_game_discovery::declarations(game, &["native_hooks", "host", "creatures"])
}

const NATIVE: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/native_hook_modules.rs\"));";
const LAN: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/lan_action_modules.rs\"));";
const HOST: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/game_host_modules.rs\"));";

/// Whether `source` holds an include [`expand`] replaces. Its module list comes from the folder
/// beside the file, so such a file's items are not a function of its text alone.
fn has_generated_include(source: &str) -> bool {
    [INCLUDE, NATIVE, LAN, HOST]
        .iter()
        .any(|include| source.contains(include))
}

/// Expand the same directory-derived include before source traversal, without needing OUT_DIR.
/// Other includes are left alone: source tools must not evaluate arbitrary build-time code.
pub(crate) fn expand(path: &Path, source: &str) -> Result<String, String> {
    if !has_generated_include(source) {
        return Ok(source.to_owned());
    }
    let file = syn::parse_file(source).map_err(|e| e.to_string())?;
    let mut lines: Vec<_> = source.split_inclusive('\n').map(str::to_owned).collect();
    for item in file.items {
        if let syn::Item::Macro(item) = item
            && item.mac.path.is_ident("include")
        {
            let line = item.mac.path.segments[0].ident.span().start().line - 1;
            let declarations = match lines[line].trim_end_matches(['\r', '\n']) {
                INCLUDE => declarations(&path.with_extension(""))?,
                LAN => {
                    let directory = path.parent().ok_or("LAN actions source has no parent")?;
                    horizon_game_discovery::lan_action_modules(
                        directory,
                        Catalog::modules(directory)
                            .map_err(|e| format!("{}: {e}", directory.display()))?,
                    )?
                }
                HOST => crate::build::game_host_modules(
                    path.canonicalize()
                        .map_err(|e| format!("{}: {e}", path.display()))?
                        .ancestors()
                        .nth(6)
                        .ok_or("game host source outside the game tree")?,
                )?,
                NATIVE => horizon_game_discovery::native_hook_modules(
                    path.canonicalize()
                        .map_err(|e| format!("{}: {e}", path.display()))?
                        .ancestors()
                        .nth(6)
                        .ok_or("native hook source outside the game tree")?,
                )?,
                _ => continue,
            };
            // OUT_DIR lists need absolute paths, but materialized source must survive
            // the launcher's stage.new -> stage copy and removal of the original tree.
            let directory = path
                .parent()
                .ok_or("game source has no parent")?
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let mut declarations = syn::parse_file(&declarations).map_err(|e| e.to_string())?;
            for item in &mut declarations.items {
                let syn::Item::Mod(item) = item else { continue };
                for attribute in &mut item.attrs {
                    if let syn::Meta::NameValue(value) = &mut attribute.meta
                        && value.path.is_ident("path")
                        && let syn::Expr::Lit(value) = &mut value.value
                        && let syn::Lit::Str(literal) = &mut value.lit
                    {
                        let absolute = literal.value();
                        let relative = Path::new(&absolute)
                            .strip_prefix(&directory)
                            .map_err(|e| e.to_string())?
                            .to_string_lossy();
                        *literal = syn::LitStr::new(&relative, literal.span());
                    }
                }
            }
            lines[line] = prettyplease::unparse(&declarations);
        }
    }
    Ok(lines.concat())
}

/// Materialize generated module lists in a disposable game source copy before external tools
/// traverse it. Uses the same source view as point discovery and internals widening, without
/// widening visibility, adding points or requiring an OUT_DIR. Never pass a downloaded cache.
pub fn materialize_game_modules(root: &Path) -> Result<(), String> {
    for file in crate::source::game_files(&root.join("crates/horizon-client/src"), false)? {
        let source =
            fs::read_to_string(&file.path).map_err(|e| format!("{}: {e}", file.path.display()))?;
        let expanded = expand(&file.path, &source)?;
        if expanded != source {
            fs::write(&file.path, expanded).map_err(|e| format!("{}: {e}", file.path.display()))?;
        }
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    inline_parent_paths(&root.join("crates/horizon-client/src"), &root)
}

/// `#[path = "..."]` of a `mod x;` item, when it has one.
fn path_value(attribute: &syn::Attribute) -> Option<String> {
    let syn::Meta::NameValue(value) = &attribute.meta else {
        return None;
    };
    let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(path),
        ..
    }) = &value.value
    else {
        return None;
    };
    value.path.is_ident("path").then(|| path.value())
}

/// What in an inlined file resolves relative to the file it sits in, if anything.
#[derive(Default)]
struct Relative(Option<String>);

impl<'a> syn::visit::Visit<'a> for Relative {
    fn visit_item_mod(&mut self, item: &'a syn::ItemMod) {
        if item.content.is_none() {
            self.0.get_or_insert(format!("`mod {};`", item.ident));
        }
        syn::visit::visit_item_mod(self, item);
    }

    fn visit_attribute(&mut self, attribute: &'a syn::Attribute) {
        if path_value(attribute).is_some() {
            self.0.get_or_insert("a `#[path]`".to_owned());
        }
    }

    fn visit_macro(&mut self, mac: &'a syn::Macro) {
        if let Some(name) = mac.path.get_ident()
            && ["include", "include_str", "include_bytes"]
                .iter()
                .any(|n| name == n)
            && syn::parse2::<syn::LitStr>(mac.tokens.clone()).is_ok()
        {
            self.0
                .get_or_insert(format!("`{name}!` of a relative path"));
        }
    }
}

/// Byte offset in `source` of a span position (lines count from 1, columns in chars).
fn offset(source: &str, at: proc_macro2::LineColumn) -> usize {
    let line: usize = source
        .split_inclusive('\n')
        .take(at.line - 1)
        .map(str::len)
        .sum();
    source[line..]
        .char_indices()
        .nth(at.column)
        .map_or(source.len(), |(i, _)| line + i)
}

/// The edits that take the `mod x;` items with a `..` in their `#[path]` out of `items`: the ones
/// under `#[cfg(test)]` are removed, the others replaced by the file they name as a module body.
/// `horizon-mixins` rejects any `..` and no bundle compiles tests; module paths stay the same.
fn parent_path_edits(
    items: &[syn::Item],
    (file, source, root): (&Path, &str, &Path),
    (test, nested): (bool, bool),
    edits: &mut Vec<(usize, usize, String)>,
) -> Result<(), String> {
    use syn::spanned::Spanned;
    for item in items {
        let syn::Item::Mod(item) = item else { continue };
        let test = test
            || item.attrs.iter().any(|attribute| {
                attribute.path().is_ident("cfg")
                    && attribute
                        .parse_args::<syn::Meta>()
                        .is_ok_and(|meta| meta.path().is_ident("test"))
            });
        if let Some((_, inner)) = &item.content {
            parent_path_edits(inner, (file, source, root), (test, true), edits)?;
            continue;
        }
        let (Some(semi), Some((attribute, path))) = (
            &item.semi,
            item.attrs.iter().find_map(|attribute| {
                path_value(attribute)
                    .filter(|path| {
                        Path::new(path)
                            .components()
                            .any(|part| part == std::path::Component::ParentDir)
                    })
                    .map(|path| (attribute, path))
            }),
        ) else {
            continue;
        };
        let start = offset(source, item.span().start());
        let end = offset(source, semi.span.end());
        if test {
            edits.push((start, end, String::new()));
            continue;
        }
        let here = format!(
            "{}: `#[path = \"{path}\"] mod {};`",
            file.display(),
            item.ident
        );
        if nested {
            return Err(format!(
                "{here} sits inside an inline module, which is not handled"
            ));
        }
        let target = file
            .parent()
            .ok_or("game source has no parent")?
            .join(&path)
            .canonicalize()
            .map_err(|e| format!("{here}: {e}"))?;
        if !target.starts_with(root) {
            return Err(format!("{here} names a file outside the source tree"));
        }
        let body = fs::read_to_string(&target).map_err(|e| format!("{here}: {e}"))?;
        let body = body.trim_start_matches('\u{feff}').trim_end();
        let mut relative = Relative::default();
        syn::visit::Visit::visit_file(
            &mut relative,
            &syn::parse_file(body).map_err(|e| format!("{here}: {e}"))?,
        );
        if let Some(what) = relative.0 {
            return Err(format!(
                "{here}: {} holds {what}, which would resolve differently once inlined",
                target.display()
            ));
        }
        let from = offset(source, attribute.pound_token.span.start());
        let to = offset(source, attribute.bracket_token.span.close().end());
        let tail = source[to..offset(source, semi.span.start())].trim_start();
        edits.push((
            start,
            end,
            format!("{}{tail} {{\n{body}\n}}", &source[start..from]),
        ));
    }
    Ok(())
}

/// Rewrite every file under `src` so no `mod x;` keeps a `#[path]` with a `..`.
fn inline_parent_paths(src: &Path, root: &Path) -> Result<(), String> {
    for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            inline_parent_paths(&path, root)?;
            continue;
        }
        let source = match fs::read_to_string(&path) {
            Ok(source)
                if path.extension().is_some_and(|e| e == "rs") && source.contains("#[path") =>
            {
                source
            }
            _ => continue,
        };
        let file = syn::parse_file(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut edits = Vec::new();
        parent_path_edits(
            &file.items,
            (&path, &source, root),
            (false, false),
            &mut edits,
        )?;
        let mut code = source.clone();
        for (start, end, text) in edits.into_iter().rev() {
            code.replace_range(start..end, &text);
        }
        if code != source {
            fs::write(&path, code).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

pub(crate) fn parse(path: &Path, source: &str) -> Result<syn::File, String> {
    syn::parse_file(&expand(path, source)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// [`parse`], for a walk that follows `mod` declarations and `include!`s and reads nothing else:
/// the file is cut down to those (and its inner attributes), which is all the walk looks at.
/// While the points cache is on ([`crate::incremental`]), the cut-down file is stored by the
/// file's content, so only a changed file is parsed in full. A file whose module list is
/// generated from its folder is always parsed in full and expanded, as [`parse`] does.
pub(crate) fn parse_layout(path: &Path, source: &str) -> Result<syn::File, String> {
    if !crate::incremental::active() || has_generated_include(source) {
        return parse(path, source);
    }
    crate::incremental::cached(
        "layout",
        &crate::incremental::digest(&[source.as_bytes()]),
        || {
            let file = syn::parse_file(source).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(layout(file))
        },
        |file| quote::ToTokens::to_token_stream(file).to_string(),
        |text| syn::parse_file(text).ok(),
    )
}

/// `file` without everything a module walk ignores: only inner attributes, `mod`s (inline ones
/// cut down likewise) and `include!`s remain.
fn layout(file: syn::File) -> syn::File {
    fn items(list: Vec<syn::Item>) -> Vec<syn::Item> {
        list.into_iter()
            .filter_map(|item| match item {
                syn::Item::Macro(item) if item.mac.path.is_ident("include") => {
                    Some(syn::Item::Macro(item))
                }
                syn::Item::Mod(mut item) => {
                    if let Some((_, inner)) = &mut item.content {
                        *inner = items(std::mem::take(inner));
                    }
                    Some(syn::Item::Mod(item))
                }
                _ => None,
            })
            .collect()
    }
    syn::File {
        shebang: None,
        attrs: file.attrs,
        items: items(file.items),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn materialization_writes_a_plain_module_view_without_instrumentation() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("materialized-areas-{}", std::process::id()));
        let src = root.join("crates/horizon-client/src");
        let area = src.join("game/runtime");
        fs::create_dir_all(&area).unwrap();
        fs::write(area.join(".game-area"), "").unwrap();
        fs::write(src.join("game.rs"), format!("{INCLUDE}\n")).unwrap();
        let body = "fn untouched() -> u32 { 7 }";
        fs::write(area.join("feature.rs"), body).unwrap();
        materialize_game_modules(&root).unwrap();
        let source = fs::read_to_string(src.join("game.rs")).unwrap();
        let file = syn::parse_file(&source).unwrap();
        let [syn::Item::Mod(module)] = file.items.as_slice() else {
            panic!("{source}")
        };
        assert_eq!(module.ident, "feature");
        let syn::Meta::NameValue(path) = &module.attrs[0].meta else {
            panic!("{source}")
        };
        let syn::Expr::Lit(value) = &path.value else {
            panic!("{source}")
        };
        let syn::Lit::Str(relative) = &value.lit else {
            panic!("{source}")
        };
        assert_eq!(
            fs::read_to_string(src.join(relative.value())).unwrap(),
            body
        );
        assert_eq!(fs::read_to_string(area.join("feature.rs")).unwrap(), body);
        materialize_game_modules(&root).unwrap();
        assert_eq!(fs::read_to_string(src.join("game.rs")).unwrap(), source);
        fs::remove_dir_all(root).unwrap();
    }

    /// Git for Windows checks sources out with CRLF by default.
    #[test]
    fn an_include_is_expanded_whatever_ends_its_line() {
        let directory = std::env::temp_dir().join(format!("lan-line-ends-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let root = directory.join("mod.rs");
        fs::write(directory.join("turns.rs"), "").unwrap();
        for end in ["\n", "\r\n"] {
            let source =
                format!("include!(concat!(env!(\"OUT_DIR\"), \"/lan_action_modules.rs\"));{end}");
            fs::write(&root, &source).unwrap();
            let code = expand(&root, &source).unwrap();
            assert!(code.contains("mod turns;"), "{end:?}");
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn lan_actions_are_discovered_without_lists_and_reject_shared_methods() {
        let directory = std::env::temp_dir().join(format!("lan-actions-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let include = "include!(concat!(env!(\"OUT_DIR\"), \"/lan_action_modules.rs\"));";
        let root = directory.join("mod.rs");
        fs::write(&root, include).unwrap();
        fs::write(directory.join("shared.rs"), "struct State;").unwrap();
        fs::write(
            directory.join("turns.rs"),
            "impl Game { fn turn(&self) {} }",
        )
        .unwrap();
        let code = expand(&root, include).unwrap();
        assert!(code.contains("mod turns;"));
        assert!(!code.contains("mod shared;") && !code.contains("mod mod;"));
        fs::write(directory.join("new_area.rs"), "").unwrap();
        assert!(expand(&root, include).unwrap().contains("mod new_area;"));
        fs::write(
            directory.join("shared.rs"),
            "impl Game<'_> { fn vehicle_has_other_viewers() {} } impl Game<'_> { fn __fnr_vehicle_has_other_viewers(f: fn()) -> bool { true } fn __fnr_get_vehicle_has_other_viewers() -> Option<fn()> { None } }", 
        )
        .unwrap();
        assert!(
            horizon_game_discovery::lan_action_modules(
                &directory,
                Catalog::modules(&directory).unwrap()
            )
            .is_ok()
        );
        for file in ["shared.rs", "mod.rs"] {
            fs::write(
                directory.join(file),
                "impl Game<'_> { fn misplaced(&self) {} }",
            )
            .unwrap();
            assert!(
                horizon_game_discovery::lan_action_modules(
                    &directory,
                    Catalog::modules(&directory).unwrap()
                )
                .unwrap_err()
                .contains("action area")
            );
            fs::write(directory.join(file), "").unwrap();
        }
        fs::remove_dir_all(directory).unwrap();
        let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../horizon-client/src/game");
        let directory = game.join("network/lan_actions");
        let actual = horizon_game_discovery::lan_action_modules(
            &directory,
            Catalog::modules(&directory).unwrap(),
        )
        .unwrap();
        assert!(!actual.contains("mod shared;"));
        assert!(actual.contains("mod packets;"));
    }

    #[test]
    #[ignore = "daily"]
    fn existing_game_exports_keep_their_visibility() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../horizon-client/src");
        let code = declarations(&src.join("game")).unwrap();
        for (name, visibility) in [
            ("cushions", "pub(crate)"),
            ("mods", "pub(crate)"),
            ("native_block_entity_draw", "pub"),
            ("native_client_services", "pub"),
        ] {
            assert!(code.contains(&format!("{visibility} mod {name};")));
        }
        let files = crate::source::game_files(&src, true).unwrap();
        let game_tests = "horizon_client::game::game_tests";
        assert!(files.iter().any(|file| file.module == game_tests));
    }

    #[test]
    fn discovery_preserves_scope_cfg_and_visibility_and_rejects_drift() {
        let root = std::env::temp_dir().join(format!("game-areas-{}", std::process::id()));
        let game = root.join("game");
        let area = game.join("network");
        fs::create_dir_all(&area).unwrap();
        fs::write(area.join(".game-area"), "").unwrap();
        let source = format!("const DOC: &str = r#\"\n{INCLUDE}\n\"#;\n{INCLUDE}");
        fs::write(root.join("game.rs"), &source).unwrap();
        assert!(
            expand(&root.join("game.rs"), &source)
                .unwrap()
                .contains(INCLUDE)
        );
        fs::create_dir_all(area.join("remote")).unwrap();
        fs::write(area.join("remote/mod.rs"), "mod child;").unwrap();
        fs::write(area.join("remote/child.rs"), "").unwrap();
        fs::write(area.join("probe_tests.rs"), "").unwrap();
        fs::write(area.join("game_tests.rs"), "// game-module-cfg: always\n").unwrap();
        fs::write(
            area.join("service.rs"),
            "// game-module-visibility: pub(crate)\n",
        )
        .unwrap();
        let files = crate::source::game_files(&root, false).unwrap();
        let names: Vec<_> = files.iter().map(|file| file.module.as_str()).collect();
        assert!(names.contains(&"horizon_client::game::remote::child"));
        assert!(names.contains(&"horizon_client::game::game_tests"));
        assert!(
            !names
                .iter()
                .any(|name| name.contains("probe_tests") || name.contains("network"))
        );
        let code = declarations(&game).unwrap();
        assert!(code.contains("pub(crate) mod service;"));
        fs::write(area.join("new_feature.rs"), "").unwrap();
        assert!(declarations(&game).unwrap().contains("mod new_feature;"));
        fs::write(game.join("loose.rs"), "").unwrap();
        assert!(declarations(&game).unwrap_err().contains("area folder"));
        fs::remove_file(game.join("loose.rs")).unwrap();
        let other = game.join("world");
        fs::create_dir(&other).unwrap();
        fs::write(other.join(".game-area"), "").unwrap();
        fs::write(other.join("remote.rs"), "").unwrap();
        assert!(
            declarations(&game)
                .unwrap_err()
                .contains("duplicate game module remote")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parent_paths_are_removed_under_cfg_test_inlined_otherwise_and_refused_when_unsafe() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("tree/crates/horizon-client/src");
        fs::create_dir_all(src.join("a")).unwrap();
        fs::create_dir_all(src.join("shared")).unwrap();
        let root = dir.path().join("tree").canonicalize().unwrap();
        let src = root.join("crates/horizon-client/src");
        fs::write(
            src.join("shared/plain.rs"),
            "//! Docs.\n#![allow(dead_code)]\nfn plain() {}",
        )
        .unwrap();
        let source = "#[path = \"../shared/plain.rs\"]\npub(super) mod plain;\n#[cfg(test)]\n#[path = \"../shared/missing_tests.rs\"]\nmod tests;\nfn keep() {}\n";
        fs::write(src.join("a/mod.rs"), source).unwrap();
        inline_parent_paths(&src, &root).unwrap();
        let code = fs::read_to_string(src.join("a/mod.rs")).unwrap();
        assert_eq!(
            code,
            "pub(super) mod plain {\n//! Docs.\n#![allow(dead_code)]\nfn plain() {}\n}\n\nfn keep() {}\n"
        );
        syn::parse_file(&code).unwrap();
        assert!(!code.contains(".."));
        // Nothing is left to rewrite.
        inline_parent_paths(&src, &root).unwrap();
        assert_eq!(fs::read_to_string(src.join("a/mod.rs")).unwrap(), code);
        for (target, holds) in [
            ("mod child;", "mod child;"),
            ("include_str!(\"x.txt\");", "include_str!"),
        ] {
            fs::write(src.join("shared/plain.rs"), target).unwrap();
            fs::write(src.join("a/mod.rs"), source).unwrap();
            let error = inline_parent_paths(&src, &root).unwrap_err();
            assert!(error.contains(holds), "{error}");
        }
        fs::write(
            src.join("a/mod.rs"),
            "#[path = \"../../../../../outside.rs\"]\nmod outside;\n",
        )
        .unwrap();
        fs::write(dir.path().join("outside.rs"), "").unwrap();
        let error = inline_parent_paths(&src, &root).unwrap_err();
        assert!(error.contains("outside the source tree"), "{error}");
    }
}
