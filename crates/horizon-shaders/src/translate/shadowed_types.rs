//! Variables named like their struct type. GLSL scopes a variable's name over the type's
//! (`Face face;` is common, so is `Face Face = getFace(); Face.size`); naga's frontend keeps
//! reading the name as the type after the declaration ("Expected LeftParen, found Dot"). Each such
//! variable gets a name of its own, `<name>_hzv`, at every place the name is used as a value;
//! places that use it as a type (before a name, a constructor's parenthesis, an array type's
//! brackets before a name) and member names (`a.Face`) stay as they are.
//!
//! Adapted from Starling v0.9.0 (`5432370d5736`), Copyright (c) 2026 Ludovic Marie and the Horizon contributors, MIT.

use std::collections::BTreeSet;

use super::scan::significant;
use crate::macros::lex;

fn is_name(t: &str) -> bool {
    t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

fn is_param_qualifier(t: &str) -> bool {
    matches!(
        t,
        "in" | "out"
            | "inout"
            | "const"
            | "highp"
            | "mediump"
            | "lowp"
            | "flat"
            | "smooth"
            | "noperspective"
            | "centroid"
            | "sample"
            | "patch"
            | "precise"
            | "invariant"
    )
}

/// `code` with the shadowing variables renamed, or `None` when no variable shadows a struct.
pub(super) fn rename(code: &str) -> Option<String> {
    let tokens = lex(code);
    // Significant tokens with their place among all tokens.
    let sig: Vec<usize> = (0..tokens.len())
        .filter(|&i| significant(tokens[i]))
        .collect();
    let mut structs: BTreeSet<&str> = BTreeSet::new();
    for w in sig.windows(2) {
        if tokens[w[0]] == "struct" && is_name(tokens[w[1]]) {
            structs.insert(tokens[w[1]]);
        }
    }
    if structs.is_empty() {
        return None;
    }
    let mut in_param_list = vec![false; sig.len()];
    let mut in_struct_body = vec![false; sig.len()];
    let mut brace_depth = 0usize;
    let mut struct_depths: Vec<usize> = Vec::new();
    let mut param_paren_depth = 0usize;
    for (k, &idx) in sig.iter().enumerate() {
        let tok = tokens[idx];
        if param_paren_depth > 0 {
            match tok {
                "(" => param_paren_depth += 1,
                ")" => param_paren_depth -= 1,
                _ if param_paren_depth == 1 => in_param_list[k] = true,
                _ => {}
            }
            continue;
        }
        match tok {
            "{" => {
                let opens_struct = (k >= 1 && tokens[sig[k - 1]] == "struct")
                    || (k >= 2 && tokens[sig[k - 2]] == "struct" && is_name(tokens[sig[k - 1]]));
                brace_depth += 1;
                if opens_struct {
                    struct_depths.push(brace_depth);
                }
            }
            "}" => {
                if struct_depths.last() == Some(&brace_depth) {
                    struct_depths.pop();
                }
                brace_depth = brace_depth.saturating_sub(1);
            }
            "(" if brace_depth == 0
                && k >= 2
                && is_name(tokens[sig[k - 1]])
                && tokens[sig[k - 1]] != "layout"
                && (is_name(tokens[sig[k - 2]]) || tokens[sig[k - 2]] == "]") =>
            {
                param_paren_depth = 1;
            }
            _ => {
                if !struct_depths.is_empty() {
                    in_struct_body[k] = true;
                }
            }
        }
    }
    // `S S` followed by what ends a declarator, ignoring struct fields (`struct Holder { S S; }`).
    let mut shadowed: BTreeSet<&str> = BTreeSet::new();
    for k in 0..sig.len().saturating_sub(2) {
        if in_struct_body[k] || in_struct_body[k + 1] {
            continue;
        }
        let (a, b, c) = (tokens[sig[k]], tokens[sig[k + 1]], tokens[sig[k + 2]]);
        if a == b && structs.contains(a) && matches!(c, "=" | ";" | "," | ")" | "[") {
            shadowed.insert(a);
        }
    }
    if shadowed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() + 64);
    let mut position: usize = 0; // index into `sig` of the token being written
    for t in &tokens {
        if !significant(t) {
            out.push_str(t);
            continue;
        }
        let k = position;
        position += 1;
        if !shadowed.contains(t) {
            out.push_str(t);
            continue;
        }
        let previous = k.checked_sub(1).map(|p| tokens[sig[p]]);
        let mut next = k + 1;
        // Array type brackets (`S[2][2] a`), skipped to see what follows them.
        while sig.get(next).is_some_and(|&n| tokens[n] == "[") {
            let mut depth = 0;
            while let Some(&n) = sig.get(next) {
                match tokens[n] {
                    "[" => depth += 1,
                    "]" => depth -= 1,
                    _ => {}
                }
                next += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        let following = sig.get(next).map(|&n| tokens[n]);
        let unnamed_param = in_param_list[k]
            && matches!(following, Some(")") | Some(","))
            && previous.is_some_and(|p| matches!(p, "(" | ",") || is_param_qualifier(p));
        // A name before a name is a type; so is one before a parenthesis (a constructor) or an
        // unnamed function-prototype parameter.
        let as_type = following.is_some_and(is_name) || following == Some("(") || unnamed_param;
        let member = previous == Some(".");
        let declaration = previous == Some("struct");
        out.push_str(t);
        if !as_type && !member && !declaration && !in_struct_body[k] {
            out.push_str("_hzv");
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::rename;

    #[test]
    fn a_variable_named_like_its_struct_is_renamed_where_it_is_a_value() {
        let code = "struct Face { vec4 bounds; };\n\
                    vec4 f(Face a) {\n    Face Face = make(a);\n    if (Face.bounds.z < 1.0) return Face(a.bounds);\n    \
                    Face list[2];\n    return take(Face, list[0].bounds) + a.Face;\n}\n";
        assert_eq!(
            rename(code).as_deref(),
            Some(
                "struct Face { vec4 bounds; };\n\
                 vec4 f(Face a) {\n    Face Face_hzv = make(a);\n    if (Face_hzv.bounds.z < 1.0) return Face(a.bounds);\n    \
                 Face list[2];\n    return take(Face_hzv, list[0].bounds) + a.Face;\n}\n"
            )
        );
        assert_eq!(rename("struct A { int a; };\nA b = A(1);\n"), None);
    }

    #[test]
    fn keeps_multidim_array_types_and_unnamed_prototype_parameters_as_types() {
        let code = "struct Face { vec4 bounds; };\n\
                    Face f(Face);\n\
                    void g(in Face, Face[2][2]);\n\
                    void p(Face Face) { Face.bounds; }\n\
                    vec4 q(Face a) {\n    Face[2][2] grid;\n    Face Face = f(a);\n    return take(Face, grid[0][0].bounds);\n}\n";
        assert_eq!(
            rename(code).as_deref(),
            Some(
                "struct Face { vec4 bounds; };\n\
                 Face f(Face);\n\
                 void g(in Face, Face[2][2]);\n\
                 void p(Face Face_hzv) { Face_hzv.bounds; }\n\
                 vec4 q(Face a) {\n    Face[2][2] grid;\n    Face Face_hzv = f(a);\n    return take(Face_hzv, grid[0][0].bounds);\n}\n"
            )
        );
    }

    #[test]
    fn does_not_rename_struct_members_named_like_their_type() {
        let standalone = "struct Face { vec4 bounds; };\n\
                          struct Holder { Face Face; };\n\
                          vec4 f(Holder h) { return h.Face.bounds; }\n";
        assert_eq!(rename(standalone), None);

        let combined = "struct Face { vec4 bounds; };\n\
                        struct Holder { Face Face; };\n\
                        vec4 f(Holder h) {\n    Face Face = h.Face;\n    return Face.bounds;\n}\n";
        assert_eq!(
            rename(combined).as_deref(),
            Some(
                "struct Face { vec4 bounds; };\n\
                 struct Holder { Face Face; };\n\
                 vec4 f(Holder h) {\n    Face Face_hzv = h.Face;\n    return Face_hzv.bounds;\n}\n"
            )
        );
    }
}
