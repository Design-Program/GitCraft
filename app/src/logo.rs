//! The app's logo (green rounded square with an up and a down arrow) drawn
//! as pixels. Used for the window icon at runtime and, from build.rs, for the
//! .exe / shortcut icon. Same shape as `app::logo`, which paints it in the UI.

const GREEN: [f32; 3] = [35.0, 134.0, 54.0];

fn in_rounded_square(px: f32, py: f32, s: f32, r: f32) -> bool {
    let c = s / 2.0;
    let dx = (px - c).abs();
    let dy = (py - c).abs();
    if dx > c || dy > c {
        return false;
    }
    let qx = dx - (c - r);
    let qy = dy - (c - r);
    if qx <= 0.0 || qy <= 0.0 {
        return true;
    }
    qx * qx + qy * qy <= r * r
}

fn dist_to_segment(px: f32, py: f32, seg: (f32, f32, f32, f32)) -> f32 {
    let (x1, y1, x2, y2) = seg;
    let (vx, vy) = (x2 - x1, y2 - y1);
    let len2 = vx * vx + vy * vy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - x1) * vx + (py - y1) * vy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (x1 + t * vx, y1 + t * vy);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// RGBA pixels (not premultiplied), `size` × `size`.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32;
    let radius = s * 0.22;
    let c = s / 2.0;
    let half_w = (s * 0.095).max(1.7) / 2.0;
    let dx = s * 0.17;
    let h = s * 0.26;
    let a = s * 0.13;
    let segs = [
        // up arrow (left)
        (c - dx, c + h, c - dx, c - h),
        (c - dx - a, c - h + a, c - dx, c - h),
        (c - dx + a, c - h + a, c - dx, c - h),
        // down arrow (right)
        (c + dx, c - h, c + dx, c + h),
        (c + dx - a, c + h - a, c + dx, c + h),
        (c + dx + a, c + h - a, c + dx, c + h),
    ];
    const N: u32 = 4; // 4×4 samples per pixel for smooth edges
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut bg = 0u32;
            let mut fg = 0u32;
            for sy in 0..N {
                for sx in 0..N {
                    let px = x as f32 + (sx as f32 + 0.5) / N as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / N as f32;
                    if in_rounded_square(px, py, s, radius) {
                        bg += 1;
                        if segs.iter().any(|&sg| dist_to_segment(px, py, sg) <= half_w) {
                            fg += 1;
                        }
                    }
                }
            }
            let i = ((y * size + x) * 4) as usize;
            if bg == 0 {
                continue;
            }
            let white = fg as f32 / bg as f32;
            for k in 0..3 {
                out[i + k] = (GREEN[k] * (1.0 - white) + 255.0 * white).round() as u8;
            }
            out[i + 3] = ((bg as f32 / (N * N) as f32) * 255.0).round() as u8;
        }
    }
    out
}
