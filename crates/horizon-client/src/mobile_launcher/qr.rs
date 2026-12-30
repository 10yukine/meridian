//! A QR code for one short link: version 3 (29 by 29 cells), byte mode, level L.
// ponytail: one size and one mask, which holds 53 bytes. A longer text needs the larger versions, and a
// scanner that struggles the mask with the lowest penalty (ISO/IEC 18004, 7.8.3).

pub(super) const SIZE: usize = 29;
const DATA: usize = 55;
const CHECK: usize = 15;

/// Product in GF(2^8) with the polynomial 0x11d.
fn times(x: u8, y: u8) -> u8 {
    (0..8).rev().fold(0, |z: u8, at| {
        let doubled = (z << 1) ^ if z & 0x80 != 0 { 0x1d } else { 0 };
        if (y >> at) & 1 == 1 { doubled ^ x } else { doubled }
    })
}

/// The cells of `text`, row by row, dark ones true; none when it doesn't fit.
pub(super) fn code(text: &str) -> Option<[[bool; SIZE]; SIZE]> {
    let text = text.as_bytes();
    if text.len() > DATA - 2 {
        return None;
    }
    // The mode (0100), the length, the text and the end mark (0000): all half a byte off.
    let (mut words, mut half) = (Vec::with_capacity(DATA + CHECK), 0x4);
    for &byte in std::iter::once(&(text.len() as u8)).chain(text) {
        words.push(half << 4 | byte >> 4);
        half = byte & 15;
    }
    words.push(half << 4);
    words.extend([0xec, 0x11].into_iter().cycle().take(DATA - words.len()));

    let mut divisor = [0; CHECK];
    divisor[CHECK - 1] = 1;
    let mut root = 1;
    for _ in 0..CHECK {
        for at in 0..CHECK {
            divisor[at] = times(divisor[at], root) ^ divisor.get(at + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut check = [0; CHECK];
    for &word in &words {
        let factor = word ^ check[0];
        check.rotate_left(1);
        check[CHECK - 1] = 0;
        for (left, by) in check.iter_mut().zip(divisor) {
            *left ^= times(by, factor);
        }
    }
    words.extend(check);

    // The fixed patterns; what stays empty is for the data.
    let mut cells = [[None; SIZE]; SIZE];
    for at in 0..SIZE {
        cells[6][at] = Some(at % 2 == 0);
        cells[at][6] = Some(at % 2 == 0);
    }
    for (row, line) in cells.iter_mut().enumerate() {
        for (col, cell) in line.iter_mut().enumerate() {
            let ring = |x: usize, y: usize| col.abs_diff(x).max(row.abs_diff(y));
            let corner = ring(3, 3).min(ring(SIZE - 4, 3)).min(ring(3, SIZE - 4));
            if corner <= 4 {
                *cell = Some(corner != 2 && corner != 4);
            } else if ring(22, 22) <= 2 {
                *cell = Some(ring(22, 22) != 1);
            }
        }
    }
    // Level L and mask 0 with their own check bits, twice.
    let format = |at: usize| Some((0b111_0111_1100_0100 >> at) & 1 == 1);
    for at in 0..15 {
        let (row, col) = match at {
            0..6 => (at, 8),
            6 => (7, 8),
            7 => (8, 8),
            8 => (8, 7),
            _ => (8, 14 - at),
        };
        cells[row][col] = format(at);
        let (row, col) = if at < 8 { (8, SIZE - 1 - at) } else { (SIZE - 15 + at, 8) };
        cells[row][col] = format(at);
    }
    cells[SIZE - 8][8] = Some(true);

    // The data in pairs of columns from the right, up and down by turns, past the column at 6.
    let mut bits = words.iter().flat_map(|word| (0..8).rev().map(move |at| (word >> at) & 1 == 1));
    for pair in 0..SIZE / 2 {
        let right = SIZE - 1 - 2 * pair - usize::from(pair > 10);
        for step in 0..SIZE {
            let row = if pair % 2 == 0 { SIZE - 1 - step } else { step };
            for col in [right, right - 1] {
                if cells[row][col].is_none() {
                    cells[row][col] = Some(bits.next().unwrap_or(false) ^ ((row + col) % 2 == 0));
                }
            }
        }
    }
    Some(cells.map(|line| line.map(|cell| cell == Some(true))))
}

/// The rows below were read back by two decoders (OpenCV's), as were 300 codes of the same kind.
#[test]
fn a_link_becomes_the_code_that_scanners_read() {
    let rows: Vec<u32> = code("https://www.microsoft.com/link?otc=ABCD1234").unwrap()
        .iter().map(|row| row.iter().fold(0, |bits, &dark| bits << 1 | u32::from(dark))).collect();
    assert_eq!(rows, [
        0x1fc4467f, 0x10483241, 0x1752525d, 0x1749e45d, 0x17494f5d, 0x10473641, 0x1fd5557f, 0x12ff00,
        0x1df128c4, 0x1a1b81c9, 0x1470187, 0x1b8d8d12, 0xac6ddcb, 0x128ed1e9, 0x1a70582b, 0x92fd0a,
        0x117dcbeb, 0x117d1cd, 0x136bc063, 0xe09984a, 0x166ef9f0, 0x16d117, 0x1fdcc75b, 0x105add19,
        0x1759e9f0, 0x1747c117, 0x175f0ab9, 0x10518b92, 0x1fdf7b3b,
    ]);
    assert!(code(&"x".repeat(53)).is_some() && code(&"x".repeat(54)).is_none());
}
