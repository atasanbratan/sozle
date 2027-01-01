#[allow(dead_code)]
#[path = "src/logo.rs"]
mod logo;

fn main() {
    println!("cargo:rerun-if-changed=src/logo.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        std::fs::write(out.join("sozle.ico"), ico()).unwrap();
        std::fs::copy("app.manifest", out.join("app.manifest")).unwrap();
        std::fs::write(out.join("app.rc"), "1 ICON \"sozle.ico\"\n1 24 \"app.manifest\"\n").unwrap();
        embed_resource::compile(out.join("app.rc"), embed_resource::NONE).manifest_required().unwrap();
    }
}

/// The program's icon, for the sizes Windows shows.
#[cfg(windows)]
fn ico() -> Vec<u8> {
    let (sizes, mut head, mut images) = ([16u32, 20, 24, 32, 48, 64], Vec::new(), Vec::new());
    head.extend([0u16, 1, sizes.len() as u16].iter().flat_map(|x| x.to_le_bytes()));
    for s in sizes {
        let at = (6 + 16 * sizes.len() + images.len()) as u32;
        // a BITMAPINFOHEADER of double height, the picture from the bottom up, and an empty mask
        let mut b = Vec::new();
        b.extend([40, s, s * 2].iter().flat_map(|x| x.to_le_bytes()));
        b.extend([1u16, 32].iter().flat_map(|x| x.to_le_bytes()));
        b.extend([0u8; 24]);
        for row in logo::icon(s, false).chunks_exact(s as usize * 4).rev() {
            b.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        b.extend(vec![0u8; (s.div_ceil(32) * 4 * s) as usize]);
        head.extend([s as u8, s as u8, 0, 0, 1, 0, 32, 0]);
        head.extend([b.len() as u32, at].iter().flat_map(|x| x.to_le_bytes()));
        images.extend(b);
    }
    [head, images].concat()
}
