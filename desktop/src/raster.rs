//! Paints egui's triangles into memory. No graphics driver needed: works the same everywhere, also in remote sessions.

use egui::epaint::{ClippedPrimitive, ImageData, Primitive, Vertex};
use egui::{Color32, TextureId, TexturesDelta};
use std::collections::HashMap;

/// Premultiplied 0xAARRGGBB.
#[derive(Default)]
pub struct Canvas {
    pub pixels: Vec<u32>,
    pub width: usize,
    pub height: usize,
    textures: HashMap<TextureId, ([usize; 2], Vec<Color32>)>,
}

/// Steps per pixel that corners are snapped to.
const SUB: i64 = 256;

impl Canvas {
    pub fn resize(&mut self, width: usize, height: usize) {
        (self.width, self.height) = (width, height);
        self.pixels.resize(width * height, 0);
    }

    pub fn update_textures(&mut self, mut delta: TexturesDelta) {
        for (id, d) in delta.set.iter().flat_map(|(id, d)| d.iter().map(move |d| (id, d))) {
            let ImageData::Color(image) = &d.image;
            let size = [image.width(), image.height()];
            let Some([x, y]) = d.pos else {
                self.textures.insert(*id, (size, image.pixels().to_vec()));
                continue;
            };
            if let Some((full, px)) = self.textures.get_mut(id) {
                for (i, row) in image.pixels().chunks_exact(size[0]).enumerate() {
                    let at = (y + i) * full[0] + x;
                    px[at..at + size[0]].copy_from_slice(row);
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
        delta.clear();
    }

    pub fn paint(&mut self, back: Color32, scale: f32, primitives: &[ClippedPrimitive]) {
        self.pixels.fill(pack(back));
        for p in primitives {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            let Some((size, texture)) = self.textures.get(&mesh.texture_id) else { continue };
            let side = |v: f32, most: usize| ((v * scale).round().max(0.0) as usize).min(most) as i64;
            let clip = [side(p.clip_rect.min.x, self.width), side(p.clip_rect.min.y, self.height), side(p.clip_rect.max.x, self.width), side(p.clip_rect.max.y, self.height)];
            for t in mesh.indices.chunks_exact(3) {
                triangle(&mut self.pixels, self.width, clip, scale, [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]), *size, texture);
            }
        }
    }
}

fn pack(c: Color32) -> u32 {
    u32::from_be_bytes([c.a(), c.r(), c.g(), c.b()])
}

fn blend(under: &mut u32, c: Color32) {
    match c.a() {
        255 => *under = pack(c),
        0 if c == Color32::TRANSPARENT => {}
        a => {
            // two channels at once; +128 and the shift round like a division by 255
            let (keep, u) = (255 - a as u32, *under);
            let scaled = |x: u32| {
                let y = x * keep + 0x0080_0080;
                ((y + ((y >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
            };
            *under = pack(c).wrapping_add(scaled(u & 0x00FF_00FF) | scaled((u >> 8) & 0x00FF_00FF) << 8);
        }
    }
}

/// Fills the pixels whose middle lies inside. A pixel on the edge of two triangles belongs to exactly one of them, or
/// half transparent shapes would get visible seams.
fn triangle(pixels: &mut [u32], width: usize, clip: [i64; 4], scale: f32, mut v: [Vertex; 3], size: [usize; 2], texture: &[Color32]) {
    let snap = |x: f32| (x * scale * SUB as f32).round() as i64;
    let mut p = v.map(|v| [snap(v.pos.x), snap(v.pos.y)]);
    let edge = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut area = edge(p[0], p[1], p[2]);
    if area == 0 {
        return;
    }
    if area < 0 {
        p.swap(1, 2);
        v.swap(1, 2);
        area = -area;
    }
    let low = |i: usize| (p[0][i].min(p[1][i]).min(p[2][i]).div_euclid(SUB)).max(clip[i]);
    let high = |i: usize| (p[0][i].max(p[1][i]).max(p[2][i]).div_euclid(SUB) + 1).min(clip[i + 2]);
    let (x0, y0, x1, y1) = (low(0), low(1), high(0), high(1));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sides = [(p[1], p[2]), (p[2], p[0]), (p[0], p[1])];
    let owned = sides.map(|(a, b)| if b[1] < a[1] || (b[1] == a[1] && b[0] > a[0]) { 0 } else { -1 });
    let flat = v[0].color == v[1].color && v[1].color == v[2].color;
    let plain = v.iter().all(|v| v.uv == egui::epaint::WHITE_UV);
    for y in y0..y1 {
        let c = [x0 * SUB + SUB / 2, y * SUB + SUB / 2];
        let mut w = sides.map(|(a, b)| edge(a, b, c));
        // each side cuts the row once: go straight to the part inside
        let (mut from, mut to) = (0, x1 - x0);
        for i in 0..3 {
            let step = -(sides[i].1[1] - sides[i].0[1]) * SUB;
            let need = -(w[i] + owned[i]); // step * n >= need
            if step > 0 {
                from = from.max((need + step - 1).div_euclid(step));
            } else if step < 0 {
                to = to.min((-need).div_euclid(-step) + 1);
            } else if need > 0 {
                to = 0;
            }
        }
        if from >= to {
            continue;
        }
        for i in 0..3 {
            w[i] += -(sides[i].1[1] - sides[i].0[1]) * SUB * from;
        }
        let row = y as usize * width + x0 as usize;
        let row = &mut pixels[row + from as usize..row + to as usize];
        if flat && plain {
            row.iter_mut().for_each(|px| blend(px, v[0].color));
            continue;
        }
        for px in row {
            let f = w.map(|w| w as f32 / area as f32);
            let mix = |a: [f32; 3]| a[0] * f[0] + a[1] * f[1] + a[2] * f[2];
            let mut c = v[0].color;
            if !flat {
                let of = [v[0].color.to_array(), v[1].color.to_array(), v[2].color.to_array()];
                let ch = |i: usize| (mix([of[0][i] as f32, of[1][i] as f32, of[2][i] as f32]) + 0.5) as u8;
                c = Color32::from_rgba_premultiplied(ch(0), ch(1), ch(2), ch(3));
            }
            if !plain {
                // glyphs stand on whole pixels, so the nearest texel is the exact one
                let at = |uv: f32, n: usize| ((uv * n as f32) as usize).min(n - 1);
                let t = texture[at(mix(v.map(|v| v.uv.y)), size[1]) * size[0] + at(mix(v.map(|v| v.uv.x)), size[0])];
                let mul = |a: u8, b: u8| ((a as u32 * b as u32 + 127) / 255) as u8;
                c = Color32::from_rgba_premultiplied(mul(c.r(), t.r()), mul(c.g(), t.g()), mul(c.b(), t.b()), mul(c.a(), t.a()));
            }
            blend(px, c);
            for i in 0..3 {
                w[i] += -(sides[i].1[1] - sides[i].0[1]) * SUB;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    /// A half transparent fan around a point: every pixel inside must be painted exactly once.
    #[test]
    fn no_seams_and_no_gaps() {
        let (w, h) = (64, 64);
        let half = Color32::from_rgba_premultiplied(0, 128, 0, 128);
        for (centre, ring) in [
            (pos2(32.0, 32.0), vec![pos2(8.0, 8.0), pos2(56.0, 8.0), pos2(56.0, 56.0), pos2(8.0, 56.0)]),
            (pos2(30.3, 29.7), (0..11).map(|i| pos2(32.0, 32.0) + 25.0 * vec2((i as f32 * 0.5712).cos(), (i as f32 * 0.5712).sin())).collect()),
        ] {
            let mut px = vec![0u32; w * h];
            for i in 0..ring.len() {
                let v = [centre, ring[i], ring[(i + 1) % ring.len()]].map(|p| Vertex::untextured(p, half));
                triangle(&mut px, w, [0, 0, w as i64, h as i64], 1.0, v, [1, 1], &[Color32::WHITE]);
            }
            assert!(px.iter().all(|p| *p == 0 || *p == 0x8000_8000), "painted twice");
            for (i, p) in px.iter().enumerate() {
                let at = pos2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                if at.distance(pos2(32.0, 32.0)) < 23.0 {
                    assert_ne!(*p, 0, "gap at {at:?}");
                }
            }
        }
    }

    #[test]
    fn blends_like_the_formula() {
        for (under, over) in [(0xFF_FF_FF_FFu32, [10, 20, 30, 40]), (0x80_40_20_10, [0, 0, 0, 200]), (0xFF_12_34_56, [1, 1, 1, 1]), (0xFF_FF_00_FF, [99, 0, 99, 100])] {
            let mut px = under;
            blend(&mut px, Color32::from_rgba_premultiplied(over[0], over[1], over[2], over[3]));
            let (got, was) = (px.to_be_bytes(), under.to_be_bytes());
            for (i, o) in [over[3], over[0], over[1], over[2]].into_iter().enumerate() {
                let want = o as f32 + was[i] as f32 * (255 - over[3]) as f32 / 255.0;
                assert!((got[i] as f32 - want).abs() <= 0.51, "{under:x} {over:?}: {got:?}");
            }
        }
    }
}
