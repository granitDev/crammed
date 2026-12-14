use std::f32::consts::TAU;

use crate::memory::{format_kb, MemorySnapshot};

const BG: [u8; 3] = [18, 20, 24];
const TRACK: [u8; 3] = [37, 41, 50];
const RING_OK: [u8; 3] = [56, 189, 248];
const RING_ELEVATED: [u8; 3] = [245, 170, 0];
const RING_WARN: [u8; 3] = [245, 0, 0];
const ELEVATED_LEVEL: f32 = 0.8;
const WARN_LEVEL: f32 = 0.6;

const ROW_COLORS: [[u8; 3]; 3] = [[241, 245, 249], [203, 213, 225], [148, 163, 184]];

/// Renders the memory ring and the top 3 apps inside it into a 32-bit BGRA buffer.
pub fn render_frame(
    buf: &mut [u8],
    width: usize,
    height: usize,
    snapshot: &MemorySnapshot,
    rgb_shifts: (u32, u32, u32),
) {
    if width == 0 || height == 0 {
        return;
    }

    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let min_dim = width.min(height) as f32;

    let r_outer = min_dim * 0.44;
    let thickness = (min_dim * 0.085).max(8.0);
    let r_inner = (r_outer - thickness).max(1.0);
    let r_mid = (r_outer + r_inner) * 0.5;
    let half_t = thickness * 0.5;

    let ratio = snapshot.usage_ratio.clamp(0.0, 1.0) as f32;
    let sweep = ratio * TAU;
    let ring_color = if snapshot.usage_ratio > ELEVATED_LEVEL.into() {
        RING_WARN
    } else if snapshot.usage_ratio > WARN_LEVEL.into() {
        RING_ELEVATED
    } else {
        RING_OK
    };

    let cap0_x = cx;
    let cap0_y = cy - r_mid;
    let cap1_x = cx + r_mid * sweep.sin();
    let cap1_y = cy - r_mid * sweep.cos();

    for y in 0..height {
        let dy = y as f32 + 0.5 - cy;
        for x in 0..width {
            let dx = x as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let d_ring = (dist - r_mid).abs() - half_t;

            let mut rgb = BG;

            if d_ring < 1.0 {
                let track_alpha = (0.5 - d_ring).clamp(0.0, 1.0);
                rgb = blend(rgb, TRACK, track_alpha);
            }

            if ratio > 0.0005 {
                let d_arc = if ratio >= 0.9995 {
                    d_ring
                } else {
                    let mut angle = dx.atan2(-dy);
                    if angle < 0.0 {
                        angle += TAU;
                    }
                    if angle <= sweep {
                        d_ring
                    } else {
                        let d0 = ((x as f32 + 0.5 - cap0_x).powi(2)
                            + (y as f32 + 0.5 - cap0_y).powi(2))
                        .sqrt()
                            - half_t;
                        let d1 = ((x as f32 + 0.5 - cap1_x).powi(2)
                            + (y as f32 + 0.5 - cap1_y).powi(2))
                        .sqrt()
                            - half_t;
                        d0.min(d1)
                    }
                };

                if d_arc < 1.0 {
                    let arc_alpha = (0.5 - d_arc).clamp(0.0, 1.0);
                    rgb = blend(rgb, ring_color, arc_alpha);
                }
            }

            put_pixel(buf, width, x, y, rgb, rgb_shifts);
        }
    }

    // Draw the percentage readout (in ring_color) above the top 3 apps inside the ring.
    let scale = ((min_dim / 150.0).floor() as usize).clamp(1, 3);
    let pct_scale = scale + 1;
    let pct_h = 7 * pct_scale;
    let pct_advance = 6 * pct_scale;
    let pct_gap = 6 * scale;

    let char_w = 5 * scale;
    let char_h = 7 * scale;
    let advance = 6 * scale;
    let line_gap = 4 * scale;
    let row_step = char_h + line_gap;

    let count = snapshot.top_apps.len().min(3);
    let apps_h = if count > 0 {
        count * char_h + (count - 1) * line_gap
    } else {
        0
    };
    let total_h = if count > 0 {
        pct_h + pct_gap + apps_h
    } else {
        pct_h
    };
    let top_y = (cy as isize - total_h as isize / 2).max(0) as usize;

    let pct_text = format!("{}%", (snapshot.usage_ratio * 100.0).round() as u32);
    let pct_w = pct_text.len() * pct_advance - pct_scale;
    let pct_x = (cx as isize - pct_w as isize / 2).max(0) as usize;
    draw_text(
        buf,
        width,
        height,
        pct_x,
        top_y,
        &pct_text,
        pct_scale,
        5 * pct_scale,
        pct_advance,
        ring_color,
        rgb_shifts,
    );

    if count == 0 {
        return;
    }

    let start_y = top_y + pct_h + pct_gap;

    // Available horizontal chord width inside the ring at the top/bottom app row.
    let bottom_dy = (start_y + apps_h) as f32 - cy + 4.0;
    let top_dy = (cy - start_y as f32).abs() + 4.0;
    let max_dy = bottom_dy.max(top_dy);
    let usable_r = (r_inner - 10.0).max(16.0);
    let chord_w = if max_dy < usable_r {
        2.0 * (usable_r * usable_r - max_dy * max_dy).sqrt()
    } else {
        usable_r * 1.4
    };
    let max_chars = ((chord_w as usize + scale) / advance).max(6);

    let formatted: Vec<String> = snapshot
        .top_apps
        .iter()
        .take(3)
        .map(|(name, kb)| format_entry(name, *kb, max_chars))
        .collect();

    let block_chars = formatted.iter().map(|s| s.len()).max().unwrap_or(0);
    let block_w = block_chars * advance - scale.min(advance);
    let start_x = (cx as isize - block_w as isize / 2).max(0) as usize;

    for (i, line) in formatted.iter().enumerate() {
        let y = start_y + i * row_step;
        let color = ROW_COLORS[i.min(ROW_COLORS.len() - 1)];
        draw_text(
            buf, width, height, start_x, y, line, scale, char_w, advance, color, rgb_shifts,
        );
    }
}

fn format_entry(name: &str, kb: u64, max_chars: usize) -> String {
    let size = format_kb(kb);
    let min_gap = 1;
    let name_budget = max_chars.saturating_sub(size.len() + min_gap);
    if name_budget == 0 {
        return size;
    }

    let clean_name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .collect();

    let truncated = if clean_name.len() > name_budget {
        if name_budget > 2 {
            format!("{}..", &clean_name[..name_budget - 2])
        } else {
            clean_name[..name_budget].to_string()
        }
    } else {
        clean_name
    };

    let pad = max_chars
        .saturating_sub(truncated.len() + size.len())
        .max(min_gap);
    format!("{truncated}{}{size}", " ".repeat(pad))
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    buf: &mut [u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    text: &str,
    scale: usize,
    _char_w: usize,
    advance: usize,
    color: [u8; 3],
    rgb_shifts: (u32, u32, u32),
) {
    for (idx, ch) in text.bytes().enumerate() {
        let glyph = glyph_5x7(ch);
        let gx = x + idx * advance;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if (bits >> (4 - col)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = gx + col * scale + sx;
                            let py = y + row * scale + sy;
                            if px < width && py < height {
                                put_pixel(buf, width, px, py, color, rgb_shifts);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn blend(bg: [u8; 3], fg: [u8; 3], alpha: f32) -> [u8; 3] {
    let inv = 1.0 - alpha;
    [
        (bg[0] as f32 * inv + fg[0] as f32 * alpha + 0.5) as u8,
        (bg[1] as f32 * inv + fg[1] as f32 * alpha + 0.5) as u8,
        (bg[2] as f32 * inv + fg[2] as f32 * alpha + 0.5) as u8,
    ]
}

#[inline]
fn put_pixel(
    buf: &mut [u8],
    width: usize,
    x: usize,
    y: usize,
    rgb: [u8; 3],
    (r_shift, g_shift, b_shift): (u32, u32, u32),
) {
    let pixel =
        ((rgb[0] as u32) << r_shift) | ((rgb[1] as u32) << g_shift) | ((rgb[2] as u32) << b_shift);
    let offset = (y * width + x) * 4;
    let bytes = pixel.to_le_bytes();
    buf[offset..offset + 4].copy_from_slice(&bytes);
}

/// Compact 5x7 bitmap font (uppercase + lowercase + digits + common punctuation).
fn glyph_5x7(ch: u8) -> [u8; 7] {
    match ch {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        b'-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        b'/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        b':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        b'+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        b'(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        b')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        b'0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        b'1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        b'3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        b'4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        b'5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        b'6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        b'7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        b'9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        b'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        b'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        b'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        b'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        b'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        b'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        b'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        b'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        b'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        b'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        b'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        b'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        b'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        b'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        b'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        b'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        b'c' => [0x00, 0x00, 0x0E, 0x10, 0x10, 0x11, 0x0E],
        b'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        b'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        b'f' => [0x06, 0x08, 0x1E, 0x08, 0x08, 0x08, 0x08],
        b'g' => [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x0E],
        b'h' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11],
        b'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        b'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        b'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        b'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        b'n' => [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11],
        b'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        b'p' => [0x00, 0x00, 0x1E, 0x11, 0x1E, 0x10, 0x10],
        b'q' => [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x01],
        b'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        b's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        b't' => [0x08, 0x08, 0x1E, 0x08, 0x08, 0x09, 0x06],
        b'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        b'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A],
        b'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        b'y' => [0x00, 0x00, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        b'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        _ => [0x0E, 0x11, 0x02, 0x04, 0x04, 0x00, 0x04],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_truncates_entries() {
        assert_eq!(
            format_entry("firefox", 2 * 1024 * 1024, 15),
            "firefox    2.0G"
        );
        assert_eq!(
            format_entry("very-long-application-name", 512 * 1024, 15),
            "very-lon.. 512M"
        );
    }
}
