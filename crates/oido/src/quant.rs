//! Row quantization and the quantized linear layer.

// Ported from esp32/components/tinyasr/kernels.c:77-91, 183-211 and 338-533,
// and tasr_nemo.c:322-331 at commit c8d60325ba8bffd4bad65a9ac63c713ee64d1aae.

use crate::mathx::rne;
use crate::parallel::{Parallel, split_rows};

/// Outputs of one tile of the blocked int4 layout.
const TILE: usize = 16;

/// Weights that one 16-byte group of packed int4 holds.
const UNPACKED: usize = 32;

/// Rows that share one pass over the weights.
const ROW_BLOCK: usize = 64;

/// Widest int8 input that is summed in one piece.
///
/// Wider rows, such as those of the front-end projection, are summed in
/// slices so that a slice of [`ROW_BLOCK`] rows stays in the data cache while
/// every weight row passes over it.
const SPLIT_ABOVE: usize = 1_024;

/// Inputs of one slice, at most: 64 rows of them fill 32 KB.
const SLICE_INPUTS: usize = 512;

/// Widest input of a blocked layer whose tile unpacks on the stack.
///
/// The model's widest is 704. Wider layers take the slower path that unpacks
/// as it goes.
const MAX_UNPACKED_INPUTS: usize = 768;

/// Quantizes `x` symmetrically to int8, zero-pads `xq`, and returns the scale.
pub(crate) fn quant_vec(x: &[f32], xq: &mut [i8]) -> f32 {
    // Positive IEEE floats have the same order as their unsigned bits. This
    // lets the S3 scan with integer loads and MAXU, without crossing the FPU.
    let (groups, tail) = x.as_chunks::<4>();
    let magnitude = |max: u32, &v: &f32| max.max(v.abs().to_bits());
    let mut bits = 1e-30f32.to_bits();
    for group in groups {
        bits = group.iter().fold(bits, magnitude);
    }
    bits = tail.iter().fold(bits, magnitude);
    let mut max = f32::from_bits(bits);
    if max.is_nan() {
        // Like the reference comparison, ignore unordered magnitudes.
        max = x.iter().fold(1e-30f32, |m, v| m.max(v.abs()));
    }
    let inverse = 127.0 / max;
    let (head, padding) = xq.split_at_mut(x.len());
    let quantize = |v| rne(v * inverse) as i8;
    let (bulk, rest) = head.as_chunks_mut::<4>();
    for (dst, group) in bulk.iter_mut().zip(groups) {
        *dst = group.map(quantize);
    }
    for (dst, &v) in rest.iter_mut().zip(tail) {
        *dst = quantize(v);
    }
    padding.fill(0);
    max / 127.0
}

/// Quantizes `rows` rows of `k` values, each with its own scale.
///
/// Rows start `ldx` values apart in `x` and `ldq` apart in `xq`, and are
/// zero-padded to `kp`.
#[expect(
    clippy::too_many_arguments,
    reason = "the shape of the source and the destination are independent"
)]
pub(crate) fn quant_rows(
    x: &[f32],
    rows: usize,
    k: usize,
    ldx: usize,
    xq: &mut [i8],
    ldq: usize,
    kp: usize,
    xs: &mut [f32],
) {
    for (t, scale) in xs.iter_mut().enumerate().take(rows) {
        *scale = quant_vec(&x[t * ldx..][..k], &mut xq[t * ldq..][..kp]);
    }
}

/// Weight storage of a [`QLinear`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// `[n][kp]` bytes.
    Int8,
    /// Tiles of 16 outputs; a byte holds two consecutive inputs of one output.
    Int4Blocked,
    /// `[n][kp / 2]` bytes; byte `j` of a group holds inputs `j` and `j + 16`.
    Int4Rows,
}

/// A linear layer with int8 or int4 weights and quantized inputs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QLinear<'a> {
    pub n: usize,
    pub k: usize,
    pub kp: usize,
    pub layout: Layout,
    pub weights: &'a [u8],
    pub scales: &'a [f32],
    pub bias: &'a [f32],
}

impl QLinear<'_> {
    /// Computes `y[t][n] = sum_k(xq[t][k] * w[n][k]) * xs[t] * scales[n] + bias[n]`.
    ///
    /// Each input row holds at least `kp` values.
    pub(crate) fn forward(
        &self,
        xq: &[i8],
        ldq: usize,
        xs: &[f32],
        rows: usize,
        y: &mut [f32],
        ldy: usize,
    ) {
        match self.layout {
            Layout::Int8 if self.kp > SPLIT_ABOVE => self.forward_split(xq, ldq, xs, rows, y, ldy),
            Layout::Int8 => {
                let weights: &[i8] = bytemuck::cast_slice(self.weights);
                for n in 0..self.n {
                    let w = &weights[n * self.kp..][..self.kp];
                    for t in 0..rows {
                        let acc = dot(&xq[t * ldq..][..self.kp], w);
                        y[t * ldy + n] = self.output(n, acc, xs[t]);
                    }
                }
            }
            Layout::Int4Rows => {
                let row_bytes = self.kp / 2;
                for n in 0..self.n {
                    let packed = &self.weights[n * row_bytes..][..row_bytes];
                    for first in (0..rows).step_by(ROW_BLOCK) {
                        let mut acc = [0i32; ROW_BLOCK];
                        let count = ROW_BLOCK.min(rows - first);
                        for (group, bytes) in packed.chunks_exact(UNPACKED / 2).enumerate() {
                            let w = unpack_split(bytes);
                            for (t, acc) in acc.iter_mut().enumerate().take(count) {
                                let start = (first + t) * ldq + group * UNPACKED;
                                *acc += dot(&xq[start..][..UNPACKED], &w);
                            }
                        }
                        for (t, &acc) in acc.iter().enumerate().take(count) {
                            y[(first + t) * ldy + n] = self.output(n, acc, xs[first + t]);
                        }
                    }
                }
            }
            Layout::Int4Blocked => self.forward_blocked(xq, ldq, xs, rows, y, ldy),
        }
    }

    /// Splits rows across two jobs, or the outputs of a single wide int8 product.
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments of `forward` and the jobs that run it"
    )]
    pub(crate) fn forward_on(
        &self,
        parallel: &dyn Parallel,
        xq: &[i8],
        ldq: usize,
        xs: &[f32],
        rows: usize,
        y: &mut [f32],
        ldy: usize,
    ) {
        // Even one GRU state may read hundreds of KiB of int8 weights.
        let wide = self.layout == Layout::Int8 && self.weights.len() >= 32 * 1024 && self.n >= 2;
        if wide && rows == 1 {
            let input = &xq[..self.kp];
            let input_scale = xs[0];
            let project = |first: usize, out: &mut [f32]| {
                #[cfg(target_feature = "esp32s3ops")]
                crate::pie::enable();
                let weights: &[i8] = bytemuck::cast_slice(&self.weights[first * self.kp..]);
                for (((dst, w), &scale), &bias) in out
                    .iter_mut()
                    .zip(weights.chunks_exact(self.kp))
                    .zip(&self.scales[first..])
                    .zip(&self.bias[first..])
                {
                    *dst = dot(input, w) as f32 * input_scale * scale + bias;
                }
            };
            let mid = self.n / 2;
            let (left, right) = y[..self.n].split_at_mut(mid);
            parallel.join(&mut || project(0, left), &mut || project(mid, right));
            return;
        }
        let Some(half) = split_rows(rows) else {
            self.forward(xq, ldq, xs, rows, y, ldy);
            return;
        };
        let (top_out, bottom_out) = y.split_at_mut(half * ldy);
        let (top_scales, bottom_scales) = xs.split_at(half);
        let bottom_inputs = &xq[half * ldq..];
        parallel.join(
            &mut || self.forward(xq, ldq, top_scales, half, top_out, ldy),
            &mut || {
                // The second job may run on another core, with its own enable bit.
                #[cfg(target_feature = "esp32s3ops")]
                crate::pie::enable();
                self.forward(
                    bottom_inputs,
                    ldq,
                    bottom_scales,
                    rows - half,
                    bottom_out,
                    ldy,
                );
            },
        );
    }

    /// The int8 layout for wide inputs, in slices of [`ROW_BLOCK`] rows.
    #[cfg_attr(target_feature = "esp32s3ops", inline(never))] // Keep the S3 kernels' stacks separate.
    fn forward_split(
        &self,
        xq: &[i8],
        ldq: usize,
        xs: &[f32],
        rows: usize,
        y: &mut [f32],
        ldy: usize,
    ) {
        let weights: &[i8] = bytemuck::cast_slice(self.weights);
        // Equal slices, each a multiple of 32 inputs.
        let slices = self.kp.div_ceil(SLICE_INPUTS);
        let slice = self.kp.div_ceil(slices).next_multiple_of(32);
        for first_output in (0..self.n).step_by(TILE) {
            let outputs = TILE.min(self.n - first_output);
            for first_row in (0..rows).step_by(ROW_BLOCK) {
                let count = ROW_BLOCK.min(rows - first_row);
                let mut acc = [[0i32; TILE]; ROW_BLOCK];
                for first_input in (0..self.kp).step_by(slice) {
                    let inputs = slice.min(self.kp - first_input);
                    for j in 0..outputs {
                        let w = &weights[(first_output + j) * self.kp + first_input..][..inputs];
                        for (t, acc) in acc.iter_mut().enumerate().take(count) {
                            let x = &xq[(first_row + t) * ldq + first_input..][..inputs];
                            acc[j] += dot(x, w);
                        }
                    }
                }
                for (t, acc) in acc.iter().enumerate().take(count) {
                    let row = first_row + t;
                    let out = &mut y[row * ldy + first_output..][..outputs];
                    for (j, (value, &sum)) in out.iter_mut().zip(acc).enumerate() {
                        *value = self.output(first_output + j, sum, xs[row]);
                    }
                }
            }
        }
    }

    /// The blocked layout, one tile of 16 outputs at a time.
    ///
    /// Each tile is unpacked once, then each row is multiplied with it, on the
    /// vector unit where there is one.
    #[cfg_attr(target_feature = "esp32s3ops", inline(never))] // The S3 tile needs a 12 KiB stack frame of its own.
    fn forward_blocked(
        &self,
        xq: &[i8],
        ldq: usize,
        xs: &[f32],
        rows: usize,
        y: &mut [f32],
        ldy: usize,
    ) {
        if self.kp > MAX_UNPACKED_INPUTS {
            self.forward_blocked_streaming(xq, ldq, xs, rows, y, ldy);
            return;
        }
        let mut unpacked = UnpackedTile([0; MAX_UNPACKED_INPUTS * TILE + TILE]);
        let tile_bytes = self.kp * TILE / 2;
        for first_output in (0..self.n).step_by(TILE) {
            let packed = &self.weights[first_output / TILE * tile_bytes..][..tile_bytes];
            let scales = &self.scales[first_output..][..TILE];
            let biases = &self.bias[first_output..][..TILE];
            unpacked.fill(packed);
            for row in 0..rows {
                let acc = unpacked.dot(&xq[row * ldq..][..self.kp]);
                let out = &mut y[row * ldy + first_output..][..TILE];
                let input_scale = xs[row];
                for (((dst, sum), &scale), &bias) in out.iter_mut().zip(acc).zip(scales).zip(biases)
                {
                    *dst = sum as f32 * input_scale * scale + bias;
                }
            }
        }
    }

    /// The blocked layout, unpacking 16 inputs of a tile at a time.
    fn forward_blocked_streaming(
        &self,
        xq: &[i8],
        ldq: usize,
        xs: &[f32],
        rows: usize,
        y: &mut [f32],
        ldy: usize,
    ) {
        let tile_bytes = self.kp * TILE / 2;
        for first_output in (0..self.n).step_by(TILE) {
            let tile = &self.weights[first_output / TILE * tile_bytes..][..tile_bytes];
            for first_row in (0..rows).step_by(ROW_BLOCK) {
                let count = ROW_BLOCK.min(rows - first_row);
                let mut acc = [[0i32; TILE]; ROW_BLOCK];
                // Eight packed lines at a time are 16 inputs of all 16 outputs.
                for (group, bytes) in tile.chunks_exact(8 * TILE).enumerate() {
                    let mut w = [[0i8; TILE]; TILE];
                    for (pair, line) in w.chunks_exact_mut(2).zip(bytes.chunks_exact(TILE)) {
                        for (j, &byte) in line.iter().enumerate() {
                            pair[0][j] = low_nibble(byte);
                            pair[1][j] = high_nibble(byte);
                        }
                    }
                    for (t, acc) in acc.iter_mut().enumerate().take(count) {
                        let start = (first_row + t) * ldq + group * TILE;
                        for (&x, weights) in xq[start..][..TILE].iter().zip(&w) {
                            let x = i32::from(x);
                            for (sum, &weight) in acc.iter_mut().zip(weights) {
                                *sum += x * i32::from(weight);
                            }
                        }
                    }
                }
                for (t, acc) in acc.iter().enumerate().take(count) {
                    let row = first_row + t;
                    let out = &mut y[row * ldy + first_output..][..TILE];
                    for (j, (value, &sum)) in out.iter_mut().zip(acc).enumerate() {
                        *value = self.output(first_output + j, sum, xs[row]);
                    }
                }
            }
        }
    }

    /// Float epilogue of an integer sum, in the evaluation order of the C engine.
    #[inline]
    fn output(&self, n: usize, acc: i32, input_scale: f32) -> f32 {
        acc as f32 * input_scale * self.scales[n] + self.bias[n]
    }
}

/// One tile of the blocked layout, unpacked to `[kp][16]` int8 weights.
///
/// The 16 bytes after the last row are read by the vector loop, never used.
#[repr(C, align(16))]
struct UnpackedTile([i8; MAX_UNPACKED_INPUTS * TILE + TILE]);

impl UnpackedTile {
    /// Unpacks `packed`, whose lines of 16 bytes hold two inputs of each output.
    fn fill(&mut self, packed: &[u8]) {
        #[cfg(target_feature = "esp32s3ops")]
        if packed.as_ptr().addr().is_multiple_of(16) {
            crate::pie::unpack_tile(packed, &mut self.0);
            return;
        }
        for (rows, line) in self
            .0
            .chunks_exact_mut(2 * TILE)
            .zip(packed.chunks_exact(TILE))
        {
            let (even, odd) = rows.split_at_mut(TILE);
            for ((even, odd), &byte) in even.iter_mut().zip(odd).zip(line) {
                *even = low_nibble(byte);
                *odd = high_nibble(byte);
            }
        }
    }

    /// Computes one sum for each of the tile's 16 outputs.
    fn dot(&self, x: &[i8]) -> [i32; TILE] {
        #[cfg(target_feature = "esp32s3ops")]
        if x.as_ptr().addr().is_multiple_of(16) {
            let (first, rest) = x.split_at(x.len().min(crate::pie::PASS_INPUTS));
            let mut sums = crate::pie::dot_tile_pass(&self.0, first);
            if !rest.is_empty() {
                // A stack tile is at most 768 inputs, so two passes suffice.
                let more = crate::pie::dot_tile_pass(&self.0[first.len() * TILE..], rest);
                for (sum, extra) in sums.iter_mut().zip(more) {
                    *sum += extra;
                }
            }
            return sums;
        }
        let mut acc = [0i32; TILE];
        for (&x, weights) in x.iter().zip(self.0.chunks_exact(TILE)) {
            let x = i32::from(x);
            for (sum, &weight) in acc.iter_mut().zip(weights) {
                *sum += x * i32::from(weight);
            }
        }
        acc
    }
}

/// The dot product of `x` and `w` over their common length.
///
/// The vector unit takes the 16-value groups when both start at a 16-byte
/// boundary.
#[inline]
pub(crate) fn dot(x: &[i8], w: &[i8]) -> i32 {
    let len = x.len().min(w.len());
    let (x, w) = (&x[..len], &w[..len]);
    #[cfg(target_feature = "esp32s3ops")]
    if len >= 16 && x.as_ptr().addr().is_multiple_of(16) && w.as_ptr().addr().is_multiple_of(16) {
        let whole = len / 16 * 16;
        return crate::pie::dot(&x[..whole], &w[..whole]) + scalar_dot(&x[whole..], &w[whole..]);
    }
    scalar_dot(x, w)
}

#[inline]
fn scalar_dot(x: &[i8], w: &[i8]) -> i32 {
    x.iter()
        .zip(w)
        .map(|(&a, &b)| i32::from(a) * i32::from(b))
        .sum()
}

/// Removes the offset of 8 from the low half of a packed byte.
#[inline]
fn low_nibble(byte: u8) -> i8 {
    (byte & 15) as i8 - 8
}

/// Removes the offset of 8 from the high half of a packed byte.
#[inline]
fn high_nibble(byte: u8) -> i8 {
    (byte >> 4) as i8 - 8
}

/// Unpacks 16 bytes of the row layout into 32 weights.
#[inline]
fn unpack_split(bytes: &[u8]) -> [i8; UNPACKED] {
    let mut w = [0i8; UNPACKED];
    let (low, high) = w.split_at_mut(UNPACKED / 2);
    for ((low, high), &byte) in low.iter_mut().zip(high).zip(bytes) {
        *low = low_nibble(byte);
        *high = high_nibble(byte);
    }
    w
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::mathx::tests::XorShift32;
    use crate::parallel::tests::Threads;

    fn floats(rng: &mut XorShift32, len: usize) -> Vec<f32> {
        (0..len).map(|_| rng.uniform(-4.0, 4.0)).collect()
    }

    /// An integer uniformly drawn from `[low, high]`.
    fn integer(rng: &mut XorShift32, low: i32, high: i32) -> i8 {
        let span = (high - low + 1) as u32;
        (low + (rng.next_u32() % span) as i32) as i8
    }

    #[test]
    fn quant_rows_should_match_the_reference() {
        let mut rng = XorShift32::new();
        for rows in [1, 3, 64] {
            for k in [9, 176, 352, 1280] {
                let kp = usize::next_multiple_of(k, 16);
                let mut x = floats(&mut rng, rows * k);
                // The last row has a single nonzero value, the one before it none.
                x[(rows - 1) * k..].fill(0.0);
                x[(rows - 1) * k + k / 2] = -3.5;
                if rows > 1 {
                    x[(rows - 2) * k..(rows - 1) * k].fill(0.0);
                }
                for x in [x, vec![0.0; rows * k]] {
                    let (mut xq, mut xs) = (vec![1i8; rows * kp], vec![0.0; rows]);
                    quant_rows(&x, rows, k, k, &mut xq, kp, kp, &mut xs);
                    let (mut expected_rows, mut expected_scales) =
                        (vec![2i8; rows * kp], vec![0.0; rows]);
                    oido_reference::quant_rows(
                        &x,
                        rows,
                        k,
                        k,
                        &mut expected_rows,
                        kp,
                        kp,
                        &mut expected_scales,
                    );
                    assert_eq!(xq, expected_rows, "rows {rows}, k {k}");
                    assert_eq!(bits(&xs), bits(&expected_scales), "rows {rows}, k {k}");
                }
            }
        }
    }

    fn bits(x: &[f32]) -> Vec<u32> {
        x.iter().map(|v| v.to_bits()).collect()
    }

    /// Packs `w[n][k]` (rows of `kp` values) as the model exporter does.
    fn pack(w: &[i8], n: usize, kp: usize, layout: Layout) -> Vec<u8> {
        let nibbles = |low: i8, high: i8| (low + 8) as u8 | (((high + 8) as u8) << 4);
        match layout {
            Layout::Int8 => w.iter().map(|&v| v as u8).collect(),
            Layout::Int4Blocked => {
                let mut out = Vec::new();
                for tile in 0..n / 16 {
                    for k in (0..kp).step_by(2) {
                        for j in 0..16 {
                            let row = (tile * 16 + j) * kp;
                            out.push(nibbles(w[row + k], w[row + k + 1]));
                        }
                    }
                }
                out
            }
            Layout::Int4Rows => w
                .chunks_exact(32)
                .flat_map(|block| (0..16).map(|j| nibbles(block[j], block[j + 16])))
                .collect(),
        }
    }

    fn check_qlinear(shapes: &[(usize, usize)], layout: Layout) {
        let mut rng = XorShift32::new();
        for &(n, k) in shapes {
            let bits4 = layout != Layout::Int8;
            let kp = k.next_multiple_of(if layout == Layout::Int4Rows { 32 } else { 16 });
            let (low, high) = if bits4 { (-8, 7) } else { (-127, 127) };
            let mut w = vec![0i8; n * kp];
            for row in w.chunks_exact_mut(kp) {
                row[..k].fill_with(|| integer(&mut rng, low, high));
            }
            let weights = pack(&w, n, kp, layout);
            let scales = floats(&mut rng, n);
            let bias = floats(&mut rng, n);
            let rows = 70;
            let mut xq = vec![0i8; rows * kp];
            for row in xq.chunks_exact_mut(kp) {
                row[..k].fill_with(|| integer(&mut rng, -127, 127));
            }
            let xs: Vec<f32> = (0..rows).map(|_| rng.uniform(0.001, 0.1)).collect();

            let linear = QLinear {
                n,
                k,
                kp,
                layout,
                weights: &weights,
                scales: &scales,
                bias: &bias,
            };
            let ldy = n + 3;
            let mut y = vec![0.0; rows * ldy];
            linear.forward(&xq, kp, &xs, rows, &mut y, ldy);
            let mut split = vec![0.0; rows * ldy];
            linear.forward_on(&Threads, &xq, kp, &xs, rows, &mut split, ldy);
            assert_eq!(bits(&split), bits(&y), "n {n}, k {k}, two jobs");

            let mut expected = vec![0.0; rows * ldy];
            oido_reference::QLinear {
                n,
                k,
                kp,
                bits: if bits4 { 4 } else { 8 },
                blocked: layout == Layout::Int4Blocked,
                weights: &weights,
                scales: &scales,
                bias: &bias,
            }
            .forward(&xq, kp, &xs, rows, &mut expected, ldy);
            assert_eq!(bits(&y), bits(&expected), "n {n}, k {k}");
        }
    }

    #[test]
    fn qlinear_should_match_the_reference() {
        let int8: &[(usize, usize)] = &[(64, 576), (176, 1280), (1025, 176), (176, 352)];
        let blocked: &[(usize, usize)] =
            &[(704, 176), (176, 704), (528, 176), (352, 176), (32, 1040)];
        for (shapes, layout) in [
            (int8, Layout::Int8),
            (blocked, Layout::Int4Blocked),
            (&[(40, 96)], Layout::Int4Rows),
        ] {
            check_qlinear(shapes, layout);
        }
    }

    #[test]
    fn quant_vec_should_match_the_reference() {
        let mut rng = XorShift32::new();
        for x in [floats(&mut rng, 44), vec![0.0; 44]] {
            let (mut q, mut expected) = ([1i8; 48], [2i8; 48]);
            let scale = quant_vec(&x, &mut q);
            let expected_scale = oido_reference::qvec(&x, &mut expected);
            assert_eq!(q, expected);
            assert_eq!(scale.to_bits(), expected_scale.to_bits());
        }
    }
}
