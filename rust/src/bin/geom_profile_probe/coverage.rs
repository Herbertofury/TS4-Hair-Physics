//! Neutral-fixture source mip only. No claim about game compositing.
use ts4_hair_physics::profile::ResourceKey;

pub(crate) struct Mask {
    pub mesh: ResourceKey,
    pub width: usize,
    pub height: usize,
    pub shader: u32,
    pub cells: Vec<u8>,
}

impl Mask {
    pub fn new(mesh: ResourceKey, raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() < 28 {
            return Err("mask_header");
        }
        let word = |n| u32::from_le_bytes(raw[n..n + 4].try_into().unwrap());
        let instance = u64::from_le_bytes(raw[8..16].try_into().unwrap());
        if !matches!(word(0), 0x3453cf95 | 0x2bc04edf) || instance == 0 {
            return Err("mask_source");
        }
        let (width, height, shader) = (word(16) as usize, word(20) as usize, word(24));
        if !matches!(shader, 0x548394b9 | 0x5eda9cde) {
            return Err("mask_shader");
        }
        if !(3..=8192).contains(&width)
            || !(3..=8192).contains(&height)
            || width * height != raw.len() - 28
        {
            return Err("mask_extent");
        }
        let pixels = &raw[28..];
        let mut cells = vec![0; pixels.len()];
        // Reject texture borders, holes and partially covered neighborhoods.
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let p = y * width + x;
                if pixels[p] == 255
                    && [p - width, p, p + width]
                        .iter()
                        .all(|&i| pixels[i - 1..=i + 1] == [255; 3])
                {
                    cells[p] = 1;
                }
            }
        }
        Ok(Self {
            mesh,
            width,
            height,
            shader,
            cells,
        })
    }
}

#[test]
fn holes_and_outer_edges_never_seed() {
    let mesh = ResourceKey {
        kind: 0x015a1849,
        group: 0,
        instance: 4,
    };
    let mut b: Vec<u8> = [0x3453cf95u32, 0, 1, 0, 7, 7, 0x548394b9]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    b.resize(28 + 49, 255);
    b[28 + 24] = 254;
    let m = Mask::new(mesh, &b).unwrap();
    assert_eq!(m.cells.iter().filter(|&&n| n == 1).count(), 16);
    assert_eq!(m.cells[24], 0);
    assert_eq!(m.cells[0], 0);
    assert!(Mask::new(mesh, &b[1..]).is_err());
    assert!(Mask::new(mesh, &b[..28]).is_err());
}
