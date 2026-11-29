// Adapted from Starling (https://github.com/starling-client/starling, `v0.9.0`,
// `third_party/wgpu-hal/src/vulkan/relaxed.rs`), written by Vasysik and the Starling
// contributors, under the MIT / Apache-2.0 dual license of wgpu-hal.
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Half precision (`RelaxedPrecision`) for eligible SPIR-V float ALU in fragment shaders, which
//! mobile GPUs (Adreno, Mali) execute at dual rate with lower register pressure. Coordinates,
//! texture sample coordinates, integer conversions, comparisons, and built-ins (`FragCoord`) stay
//! at full FP32 precision.

use alloc::{vec, vec::Vec};

const OP_EXT_INST: u32 = 12;
const OP_TYPE_FLOAT: u32 = 22;
const OP_TYPE_VECTOR: u32 = 23;
const OP_TYPE_MATRIX: u32 = 24;
const OP_TYPE_POINTER: u32 = 32;
const OP_FUNCTION: u32 = 54;
const OP_FUNCTION_PARAMETER: u32 = 55;
const OP_FUNCTION_CALL: u32 = 57;
const OP_VARIABLE: u32 = 59;
const OP_LOAD: u32 = 61;
const OP_STORE: u32 = 62;
const OP_ACCESS_CHAIN: u32 = 65;
const OP_IN_BOUNDS_ACCESS_CHAIN: u32 = 66;
const OP_DECORATE: u32 = 71;
const OP_VECTOR_EXTRACT_DYNAMIC: u32 = 77;
const OP_VECTOR_INSERT_DYNAMIC: u32 = 78;
const OP_VECTOR_SHUFFLE: u32 = 79;
const OP_COMPOSITE_CONSTRUCT: u32 = 80;
const OP_COMPOSITE_EXTRACT: u32 = 81;
const OP_COMPOSITE_INSERT: u32 = 82;
const OP_COPY_OBJECT: u32 = 83;
const OP_TRANSPOSE: u32 = 84;
const OP_CONVERT_F_TO_U: u32 = 109;
const OP_CONVERT_F_TO_S: u32 = 110;
const OP_F_CONVERT: u32 = 115;
const OP_BITCAST: u32 = 124;
const OP_F_NEGATE: u32 = 127;
const OP_DOT: u32 = 148;
const OP_IS_NAN: u32 = 156;
const OP_IS_INF: u32 = 157;
const OP_SELECT: u32 = 169;
const OP_DPDX: u32 = 207;
const OP_FWIDTH_COARSE: u32 = 215;
const OP_PHI: u32 = 245;
const OP_RETURN_VALUE: u32 = 254;

const DECORATION_RELAXED_PRECISION: u32 = 0;
const DECORATION_BUILT_IN: u32 = 11;
const BUILT_IN_FRAG_COORD: u32 = 15;
const STORAGE_FUNCTION: u32 = 7;

/// Returns a copy of `spv` with `OpDecorate <id> RelaxedPrecision` added to eligible 32-bit
/// floating-point arithmetic, keeping built-ins, texture coordinates, comparisons, and int casts FP32.
pub fn relax(spv: &[u32]) -> Vec<u32> {
    let Some(&bound) = spv.get(3) else {
        return spv.to_vec();
    };
    let bound = bound as usize;
    let mut float = vec![false; bound];
    let mut float_pointer = vec![false; bound];
    let mut made_of = vec![Vec::new(); bound];
    let mut goes_into = vec![Vec::new(); bound];
    let mut full = Vec::new();
    let mut screen = Vec::new();
    let mut calls = Vec::new();
    let mut params: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut function = None;
    let mut first_type = None;

    let mut link = |result: u32, operand: u32| {
        if (result as usize) < bound && (operand as usize) < bound {
            made_of[result as usize].push(operand);
            goes_into[operand as usize].push(result);
        }
    };
    for (at, op, w) in instructions(spv) {
        let id = |i: usize| w.get(i).copied().unwrap_or(u32::MAX);
        if (19..=50).contains(&op) && first_type.is_none() {
            first_type = Some(at);
        }
        match op {
            OP_TYPE_FLOAT if id(2) == 32 => mark(&mut float, id(1)),
            OP_TYPE_VECTOR | OP_TYPE_MATRIX if is(&float, id(2)) => mark(&mut float, id(1)),
            OP_TYPE_POINTER if is(&float, id(3)) => mark(&mut float_pointer, id(1)),
            OP_DECORATE if id(2) == DECORATION_BUILT_IN => {
                full.push(id(1));
                if id(3) == BUILT_IN_FRAG_COORD {
                    screen.push(id(1));
                }
            }
            OP_FUNCTION => {
                function = Some(id(2));
                params.push((id(2), Vec::new()));
            }
            OP_FUNCTION_PARAMETER => {
                if let Some(last) = params.last_mut() {
                    last.1.push(id(2));
                }
            }
            OP_RETURN_VALUE => {
                if let Some(f) = function {
                    link(f, id(1));
                }
            }
            OP_FUNCTION_CALL => {
                link(id(2), id(3));
                for arg in w.iter().skip(4) {
                    link(id(2), *arg);
                }
                calls.push((id(3), w[4.min(w.len())..].to_vec()));
            }
            OP_LOAD | OP_COPY_OBJECT | OP_TRANSPOSE | OP_F_CONVERT | OP_BITCAST => {
                link(id(2), id(3));
            }
            OP_STORE => link(id(1), id(2)),
            OP_ACCESS_CHAIN | OP_IN_BOUNDS_ACCESS_CHAIN => {
                link(id(2), id(3));
                link(id(3), id(2));
                for index in w.iter().skip(4) {
                    link(id(2), *index);
                }
            }
            OP_EXT_INST => {
                for arg in w.iter().skip(5) {
                    link(id(2), *arg);
                }
            }
            OP_COMPOSITE_EXTRACT => link(id(2), id(3)),
            OP_COMPOSITE_INSERT | OP_VECTOR_SHUFFLE => {
                link(id(2), id(3));
                link(id(2), id(4));
            }
            OP_PHI => {
                for value in w.iter().skip(3).step_by(2) {
                    link(id(2), *value);
                }
            }
            OP_COMPOSITE_CONSTRUCT
            | OP_VECTOR_EXTRACT_DYNAMIC
            | OP_VECTOR_INSERT_DYNAMIC
            | OP_SELECT
            | OP_F_NEGATE..=OP_DOT
            | OP_DPDX..=OP_FWIDTH_COARSE => {
                for operand in w.iter().skip(3) {
                    link(id(2), *operand);
                }
            }
            87..=98 => full.extend(w.iter().skip(4).copied()),
            180..=191 | OP_IS_NAN | OP_IS_INF | OP_CONVERT_F_TO_U | OP_CONVERT_F_TO_S => {
                full.extend(w.iter().skip(3).copied());
            }
            _ => {}
        }
    }
    for (callee, args) in calls {
        let Some((_, list)) = params.iter().find(|(f, _)| *f == callee) else {
            continue;
        };
        for (param, arg) in list.iter().zip(args) {
            link(*param, arg);
        }
    }

    let keep_full = reached(full, &made_of, bound);
    let keep_screen = reached(screen, &goes_into, bound);
    let relaxed = |result: u32| {
        let r = result as usize;
        r < bound && !keep_full[r] && !keep_screen[r]
    };
    let mut decorate = Vec::new();
    for (_, op, w) in instructions(spv) {
        let id = |i: usize| w.get(i).copied().unwrap_or(u32::MAX);
        let computes = matches!(
            op,
            OP_EXT_INST
                | OP_LOAD
                | OP_VECTOR_SHUFFLE
                | OP_COMPOSITE_CONSTRUCT
                | OP_COMPOSITE_EXTRACT
                | OP_SELECT
                | OP_PHI
                | OP_F_NEGATE
                | 129
                | 131
                | 133
                | 136
                | 140..=146
                | OP_DOT
        );
        if computes && is(&float, id(1)) && relaxed(id(2)) {
            decorate.push(id(2));
        }
        if op == OP_VARIABLE
            && id(3) == STORAGE_FUNCTION
            && is(&float_pointer, id(1))
            && relaxed(id(2))
        {
            decorate.push(id(2));
        }
    }
    let at = first_type.unwrap_or(5);
    let mut out = Vec::with_capacity(spv.len() + decorate.len() * 3);
    out.extend_from_slice(&spv[..at]);
    for target in decorate {
        out.extend([3 << 16 | OP_DECORATE, target, DECORATION_RELAXED_PRECISION]);
    }
    out.extend_from_slice(&spv[at..]);
    out
}

fn is(set: &[bool], id: u32) -> bool {
    set.get(id as usize).copied().unwrap_or(false)
}

/// Sets `id`'s flag, ignoring an id past the module's bound (malformed SPIR-V).
fn mark(set: &mut [bool], id: u32) {
    if let Some(flag) = set.get_mut(id as usize) {
        *flag = true;
    }
}

fn instructions(spv: &[u32]) -> impl Iterator<Item = (usize, u32, &[u32])> {
    let mut at = 5;
    std::iter::from_fn(move || {
        let head = *spv.get(at)?;
        let count = (head >> 16) as usize;
        let words = spv.get(at..at + count).filter(|_| count > 0)?;
        let start = at;
        at += count;
        Some((start, head & 0xffff, words))
    })
}

fn reached(from: Vec<u32>, edges: &[Vec<u32>], bound: usize) -> Vec<bool> {
    let mut seen = vec![false; bound];
    let mut stack = from;
    while let Some(id) = stack.pop() {
        let i = id as usize;
        if i < bound && !seen[i] {
            seen[i] = true;
            stack.extend(edges[i].iter().copied());
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(op: u32, args: &[u32]) -> Vec<u32> {
        let mut v = vec![(((args.len() + 1) as u32) << 16) | op];
        v.extend_from_slice(args);
        v
    }

    fn relaxed_targets(spv: &[u32]) -> Vec<u32> {
        instructions(spv)
            .filter_map(|(_, op, w)| {
                (op == OP_DECORATE && w.get(2) == Some(&DECORATION_RELAXED_PRECISION))
                    .then(|| w[1])
            })
            .collect()
    }

    #[test]
    fn relaxes_float_alu_while_keeping_fragcoord_and_int_casts_fp32() {
        // IDs: 1=f32, 2=fn_ptr, 3=frag_coord_var, 4=frag_load, 5=alu_add, 6=to_signed
        let mut spv = vec![0x0723_0203, 0x0001_0000, 0, 10, 0];
        spv.extend(word(OP_DECORATE, &[3, DECORATION_BUILT_IN, BUILT_IN_FRAG_COORD]));
        spv.extend(word(OP_TYPE_FLOAT, &[1, 32]));
        spv.extend(word(OP_TYPE_POINTER, &[2, STORAGE_FUNCTION, 1]));
        spv.extend(word(OP_VARIABLE, &[2, 3, STORAGE_FUNCTION]));
        spv.extend(word(OP_LOAD, &[1, 4, 3]));
        spv.extend(word(129 /* FAdd */, &[1, 5, 7, 8]));
        spv.extend(word(OP_CONVERT_F_TO_S, &[9, 6, 7]));

        let out = relax(&spv);
        let decorated = relaxed_targets(&out);
        assert!(decorated.contains(&5), "float ALU %5 should be RelaxedPrecision: {decorated:?}");
        assert!(
            !decorated.contains(&3) && !decorated.contains(&4),
            "FragCoord and its load must stay FP32: {decorated:?}"
        );
        assert!(!decorated.contains(&6), "float->int conversion must stay FP32: {decorated:?}");
    }

    #[test]
    fn a_result_id_past_the_bound_is_ignored() {
        let mut spv = vec![0x0723_0203, 0x0001_0000, 0, 4, 0];
        spv.extend(word(OP_TYPE_FLOAT, &[100, 32]));
        spv.extend(word(OP_TYPE_POINTER, &[101, STORAGE_FUNCTION, 100]));
        assert_eq!(relax(&spv), spv);
    }
}
