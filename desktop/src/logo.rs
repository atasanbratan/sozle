//! The logo: the letter ö, a small face that speaks. Drawn by code at any size: tray, window and program icon.

pub const TURQUOISE: [u8; 3] = [0x0B, 0x7A, 0x75];
pub const CREAM: [u8; 3] = [0xFF, 0xF6, 0xE6];
const LISTENING: [u8; 3] = [0xD9, 0x48, 0x2B];

// on a 100 x 100 square, also in assets/sozle.svg and the Android icon
const CORNER: f32 = 26.0;
pub const MOUTH: ([f32; 2], f32) = ([50.0, 60.0], 18.0);
pub const STROKE: f32 = 12.0;
pub const EYES: ([[f32; 2]; 2], f32) = ([[35.0, 25.0], [65.0, 25.0]], 7.5);

/// RGBA, not premultiplied.
pub fn icon(size: u32, listening: bool) -> Vec<u8> {
    let back = if listening { LISTENING } else { TURQUOISE };
    let px = 100.0 / size as f32;
    // how much of a pixel lies inside an edge at signed distance d
    let cover = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = [(x as f32 + 0.5) * px, (y as f32 + 0.5) * px];
            let to = |c: [f32; 2]| (p[0] - c[0]).hypot(p[1] - c[1]);
            let q = [(p[0] - 50.0).abs() - 50.0 + CORNER, (p[1] - 50.0).abs() - 50.0 + CORNER];
            let square = q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - CORNER;
            let mouth = (to(MOUTH.0) - MOUTH.1).abs() - STROKE / 2.0;
            let eyes = to(EYES.0[0]).min(to(EYES.0[1])) - EYES.1;
            let ink = cover(mouth.min(eyes));
            out.extend((0..3).map(|i| (back[i] as f32 * (1.0 - ink) + CREAM[i] as f32 * ink).round() as u8));
            out.push((cover(square) * 255.0).round() as u8);
        }
    }
    out
}
