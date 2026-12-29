//! The desktop and the native buttons share these shell settings and icons.
// A number Windows keeps for a setting of its own (end_task_on, seconds_on):
// on once set, but for 0.
pub fn set_on(value: Option<u32>) -> bool {
    value.is_some_and(|v| v != 0)
}

// RGBA pixels (sw × sh) made dw × dh smoothly: each pixel out the weighted
// mean of those it covers, under a tent as wide as a pixel of the coarser
// of the two (bilinear growing, area-like shrinking), on colour premultiplied
// by its alpha so edges keep no dark fringe.
pub fn resize(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    let pre: Vec<[f32; 4]> = src
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
        })
        .collect();
    // For each pixel out along one side: the pixels in, and their weights.
    let weights = |s: usize, d: usize| -> Vec<Vec<(usize, f32)>> {
        let scale = s as f32 / d as f32;
        let radius = scale.max(1.0);
        (0..d)
            .map(|i| {
                let centre = (i as f32 + 0.5) * scale;
                let lo = (centre - radius).floor().max(0.0) as usize;
                let hi = ((centre + radius).ceil() as usize).min(s);
                let mut ws: Vec<(usize, f32)> = (lo..hi).map(|j| (j, 1.0 - ((j as f32 + 0.5 - centre).abs() / radius))).filter(|w| w.1 > 0.0).collect();
                let sum: f32 = ws.iter().map(|w| w.1).sum();
                if sum > 0.0 {
                    ws.iter_mut().for_each(|w| w.1 /= sum);
                } else {
                    ws = vec![((centre as usize).min(s - 1), 1.0)];
                }
                ws
            })
            .collect()
    };
    let (across, down) = (weights(sw, dw), weights(sh, dh));
    let mut wide = vec![[0f32; 4]; dw * sh];
    for y in 0..sh {
        for (x, ws) in across.iter().enumerate() {
            let mut acc = [0f32; 4];
            for &(j, w) in ws {
                let p = pre[y * sw + j];
                (0..4).for_each(|c| acc[c] += p[c] * w);
            }
            wide[y * dw + x] = acc;
        }
    }
    let mut out = vec![0u8; dw * dh * 4];
    for (y, ws) in down.iter().enumerate() {
        for x in 0..dw {
            let mut acc = [0f32; 4];
            for &(j, w) in ws {
                let p = wide[j * dw + x];
                (0..4).for_each(|c| acc[c] += p[c] * w);
            }
            let i = (y * dw + x) * 4;
            let a = acc[3].clamp(0.0, 255.0);
            if a >= 0.5 {
                (0..3).for_each(|c| out[i + c] = (acc[c] * 255.0 / a).round().clamp(0.0, 255.0) as u8);
                out[i + 3] = a.round() as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{resize, set_on};

    #[test]
    fn a_setting_only_once_turned_on() {
        assert!(!set_on(None));
        assert!(!set_on(Some(0)));
        assert!(set_on(Some(1)));
    }

    #[test]
    fn resize_keeps_a_flat_colour_and_the_size() {
        let src: Vec<u8> = (0..16 * 16).flat_map(|_| [200, 100, 50, 255]).collect();
        for (dw, dh) in [(20, 20), (12, 12), (30, 30)] {
            let out = resize(&src, 16, 16, dw, dh);
            assert_eq!(out.len(), dw * dh * 4);
            assert!(out.chunks_exact(4).all(|p| p == [200, 100, 50, 255]));
        }
    }

    #[test]
    fn resize_softens_a_hard_edge_without_a_dark_fringe() {
        // Left half opaque white, right half fully transparent black.
        let src: Vec<u8> = (0..8 * 8).flat_map(|i| if i % 8 < 4 { [255, 255, 255, 255] } else { [0, 0, 0, 0] }).collect();
        let out = resize(&src, 8, 8, 10, 10);
        let row: Vec<&[u8]> = out.chunks_exact(4).take(10).collect();
        // Somewhere between, partly see-through; what shows is still white.
        assert!(row.iter().any(|p| p[3] > 0 && p[3] < 255));
        assert!(row.iter().filter(|p| p[3] > 0).all(|p| p[0] == 255 && p[1] == 255 && p[2] == 255));
    }
}
