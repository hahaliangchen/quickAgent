//! Filter color maps in linear light and packed data channels as raw UNORM.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Kind {
    Albedo,
    Srgb,
    Data,
}

pub(super) fn chain(mut w: u32, mut h: u32, rgba: &[u8], kind: Kind) -> Vec<u8> {
    let mut data = rgba.to_vec();
    if w == 1 && h == 1 {
        return data;
    }
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if kind == Kind::Data {
            c
        } else if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let encode = |v: f32| {
        let c = if kind == Kind::Data {
            v
        } else if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).round() as u8
    };
    let mut start = 0;
    while w > 1 || h > 1 {
        let next = data.len();
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0.0; 3];
                let mut weight = 0.0;
                let mut pixels = 0.0;
                let mut alpha = 0.0;
                // Fractional overlap prevents dropped columns and brightness drift on odd sizes.
                for j in y * h / nh..((y + 1) * h).div_ceil(nh) {
                    let dy = ((j + 1) * nh).min((y + 1) * h) - (j * nh).max(y * h);
                    for i in x * w / nw..((x + 1) * w).div_ceil(nw) {
                        let dx = ((i + 1) * nw).min((x + 1) * w) - (i * nw).max(x * w);
                        let p = start + ((j * w + i) * 4) as usize;
                        let area = (dx * dy) as f32;
                        let opacity = area * data[p + 3] as f32;
                        alpha += opacity;
                        let a = if kind == Kind::Albedo { opacity } else { area };
                        for c in 0..3 {
                            sum[c] += a * linear[data[p + c] as usize];
                        }
                        weight += a;
                        pixels += area;
                    }
                }
                data.extend(sum.map(|s| encode(s / weight.max(1.0))));
                data.push((alpha / pixels).round() as u8);
            }
        }
        start = next;
        (w, h) = (nw, nh);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn srgb_and_odd_footprints() {
        let pair = [0, 0, 0, 255, 255, 255, 255, 0];
        assert_eq!(&chain(2, 1, &pair, Kind::Data)[8..], &[128; 4]);
        assert_eq!(&chain(2, 1, &pair, Kind::Srgb)[8..], &[188, 188, 188, 128]);
        let chain = |w, h, rgba: &[u8]| chain(w, h, rgba, Kind::Albedo);
        let bw = chain(2, 1, &[0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(&bw[8..], &[188, 188, 188, 255]);
        let odd = chain(3, 1, &[0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 255]);
        assert_eq!(&odd[12..], &[255, 0, 0, 85]);
        assert_eq!(chain(5, 3, &[255; 60]).len(), (15 + 2 + 1) * 4);
    }
}
