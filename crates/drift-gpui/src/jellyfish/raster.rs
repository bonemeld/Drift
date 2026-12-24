//! Draws shaded triangles into a small picture, one over the other. GPUI takes no shaders of an app's own, and the
//! jellyfish is small enough to draw without the graphics card, the same everywhere.

/// Samples along each side of a pixel, which smooths edges.
const SAMPLES: usize = 2;

pub type Shade = [f32; 4];

/// Where a corner is, in samples from the top left, and its colour there.
#[derive(Clone, Copy)]
pub struct Corner {
    pub at: [f32; 2],
    pub shade: Shade,
}

/// How a triangle joins what is under it.
#[derive(Clone, Copy, PartialEq)]
pub enum Blend {
    Over,
    Add,
}

/// The picture being drawn; what it holds is already weighed by how solid it is.
pub struct Canvas {
    side: usize,
    samples: Vec<Shade>,
}

impl Canvas {
    /// A clear square, `pixels` on each side.
    pub fn new(pixels: usize) -> Self {
        let side = pixels * SAMPLES;
        Self {
            side,
            samples: vec![[0.; 4]; side * side],
        }
    }

    pub fn side(&self) -> f32 {
        self.side as f32
    }

    /// The samples from `low` to `high`, counted at their middles, so triangles that share an edge share no sample.
    fn span(&self, low: f32, high: f32) -> std::ops::Range<usize> {
        let place = |edge: f32| (edge - 0.5).ceil().clamp(0., self.side()) as usize;
        place(low)..place(high)
    }

    pub fn triangle(&mut self, corners: &[Corner; 3], blend: Blend) {
        let [a, b, c] = corners;
        let (ab, ac) = (
            [b.at[0] - a.at[0], b.at[1] - a.at[1]],
            [c.at[0] - a.at[0], c.at[1] - a.at[1]],
        );
        let area = ab[0] * ac[1] - ab[1] * ac[0];
        if area.abs() < 1e-6 {
            return;
        }
        let slope = |along: usize, ink: usize| {
            let (over, sign) = (1 - along, if along == 0 { 1. } else { -1. });
            let (to_b, to_c) = (b.shade[ink] - a.shade[ink], c.shade[ink] - a.shade[ink]);
            sign * (to_b * ac[over] - to_c * ab[over]) / area
        };
        let across: Shade = std::array::from_fn(|ink| slope(0, ink));
        let down: Shade = std::array::from_fn(|ink| slope(1, ink));

        let heights = corners.map(|corner| corner.at[1]);
        let top = heights.iter().copied().fold(f32::INFINITY, f32::min);
        let bottom = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        for row in self.span(top, bottom) {
            let y = row as f32 + 0.5;
            let Some((left, right)) = crossing(corners, y) else {
                continue;
            };
            for column in self.span(left, right) {
                let x = column as f32 + 0.5;
                let shade: Shade = std::array::from_fn(|ink| {
                    let value = a.shade[ink] + across[ink] * (x - a.at[0]) + down[ink] * (y - a.at[1]);
                    value.clamp(0., 1.)
                });
                lay(&mut self.samples[row * self.side + column], shade, blend);
            }
        }
    }

    /// The picture as bytes, blue first, as GPUI keeps pictures.
    pub fn bytes(&self) -> Vec<u8> {
        let pixels = self.side / SAMPLES;
        let mut bytes = Vec::with_capacity(pixels * pixels * 4);
        for row in 0..pixels {
            for column in 0..pixels {
                let mut sum = [0.; 4];
                for at in 0..SAMPLES * SAMPLES {
                    let (y, x) = (row * SAMPLES + at / SAMPLES, column * SAMPLES + at % SAMPLES);
                    let sample = self.samples[y * self.side + x];
                    sum = std::array::from_fn(|ink| sum[ink] + sample[ink]);
                }
                let solid = sum[3];
                let part = |ink: usize| match solid > 0. {
                    true => ((sum[ink] / solid).min(1.) * 255.).round() as u8,
                    false => 0,
                };
                let alpha = (solid / (SAMPLES * SAMPLES) as f32 * 255.).round() as u8;
                bytes.extend([part(2), part(1), part(0), alpha]);
            }
        }
        bytes
    }
}

/// Where the triangle's edges cross the row at `y`. Each edge is walked downwards whichever triangle it is of, so two
/// that share one find it at the same place.
fn crossing(corners: &[Corner; 3], y: f32) -> Option<(f32, f32)> {
    let mut found = [0.; 2];
    let mut count = 0;
    for at in 0..3 {
        let (one, other) = (corners[at].at, corners[(at + 1) % 3].at);
        let (high, low) = if one[1] < other[1] { (one, other) } else { (other, one) };
        if high[1] <= y && y < low[1] && count < 2 {
            found[count] = high[0] + (y - high[1]) * (low[0] - high[0]) / (low[1] - high[1]);
            count += 1;
        }
    }
    (count == 2).then(|| (found[0].min(found[1]), found[0].max(found[1])))
}

fn lay(under: &mut Shade, shade: Shade, blend: Blend) {
    let solid = shade[3];
    let kept = match blend {
        Blend::Over => 1. - solid,
        Blend::Add => 1.,
    };
    let weighed = [shade[0] * solid, shade[1] * solid, shade[2] * solid, solid];
    *under = std::array::from_fn(|ink| (weighed[ink] + under[ink] * kept).min(1.));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner(x: f32, y: f32) -> Corner {
        Corner {
            at: [x, y],
            shade: [1., 0.5, 0., 0.5],
        }
    }

    #[test]
    fn triangles_that_share_an_edge_leave_no_seam() {
        let mut canvas = Canvas::new(8);
        let side = canvas.side();
        let [a, b, c, d] = [corner(0., 0.), corner(side, 0.), corner(side, side), corner(0., side)];
        canvas.triangle(&[a, b, c], Blend::Over);
        canvas.triangle(&[c, d, a], Blend::Over);

        let bytes = canvas.bytes();
        let (pixels, _) = bytes.as_chunks::<4>();
        assert!(pixels.iter().all(|pixel| *pixel == [0, 128, 255, 128]));
    }

    #[test]
    fn a_triangle_off_the_picture_draws_nothing() {
        let mut canvas = Canvas::new(4);
        canvas.triangle(&[corner(-9., -9.), corner(-1., -9.), corner(-1., -1.)], Blend::Add);
        canvas.triangle(&[corner(20., 2.), corner(30., 2.), corner(30., 6.)], Blend::Over);
        assert!(canvas.bytes().iter().all(|byte| *byte == 0));
    }
}
