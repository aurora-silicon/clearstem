use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};

use skrifa::outline::OutlinePen;
use swash::zeno::{Command, Format, Mask, Origin, Point, Scratch, Transform};

#[derive(Debug, Clone)]
pub struct CorpusFace {
    pub id: String,
    pub path: String,
    pub face_index: u32,
    pub wght_override: i32,
    pub category: String,
    pub script: String,
    pub label: String,
    pub driver: String,
    pub has_bytecode: i32,
    pub weight: i32,
    pub sample_gids: Vec<u32>,
    pub counter_gids: Vec<u32>,
}

pub fn parse_shaped_tsv(path: &str) -> Result<Vec<CorpusFace>, Box<dyn std::error::Error>> {
    let f = File::open(path)?;
    let reader = BufReader::new(f);
    let mut out = Vec::new();
    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res?;
        if idx == 0 || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let parse_gids = |s: &str| -> Vec<u32> {
            s.split(',')
                .filter(|t| !t.is_empty())
                .filter_map(|t| t.parse::<u32>().ok())
                .collect()
        };
        out.push(CorpusFace {
            id: cols[0].to_string(),
            path: cols[1].to_string(),
            face_index: cols[2].parse().unwrap_or(0),
            wght_override: cols[3].parse().unwrap_or(0),
            category: cols[4].to_string(),
            script: cols[5].to_string(),
            label: cols[6].to_string(),
            driver: cols[7].to_string(),
            has_bytecode: cols[8].parse().unwrap_or(0),
            weight: cols[9].parse().unwrap_or(400),
            sample_gids: parse_gids(cols[10]),
            counter_gids: parse_gids(cols[11]),
        });
    }
    Ok(out)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GlyphBitmap {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Default, Clone)]
pub struct ZenoPen {
    pub commands: Vec<Command>,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub has_points: bool,
}

impl ZenoPen {
    pub fn clear(&mut self) {
        self.commands.clear();
        self.min_x = f32::INFINITY;
        self.min_y = f32::INFINITY;
        self.max_x = f32::NEG_INFINITY;
        self.max_y = f32::NEG_INFINITY;
        self.has_points = false;
    }

    #[inline]
    fn extend(&mut self, x: f32, y: f32) {
        if !self.has_points {
            self.min_x = x;
            self.max_x = x;
            self.min_y = y;
            self.max_y = y;
            self.has_points = true;
        } else {
            if x < self.min_x {
                self.min_x = x;
            }
            if x > self.max_x {
                self.max_x = x;
            }
            if y < self.min_y {
                self.min_y = y;
            }
            if y > self.max_y {
                self.max_y = y;
            }
        }
    }

    pub fn cbox(&self) -> Option<(f32, f32, f32, f32)> {
        self.has_points
            .then_some((self.min_x, self.min_y, self.max_x, self.max_y))
    }
}

impl OutlinePen for ZenoPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.extend(x, y);
        self.commands.push(Command::MoveTo(Point::new(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.extend(x, y);
        self.commands.push(Command::LineTo(Point::new(x, y)));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.extend(cx0, cy0);
        self.extend(x, y);
        self.commands
            .push(Command::QuadTo(Point::new(cx0, cy0), Point::new(x, y)));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.extend(cx0, cy0);
        self.extend(cx1, cy1);
        self.extend(x, y);
        self.commands.push(Command::CurveTo(
            Point::new(cx0, cy0),
            Point::new(cx1, cy1),
            Point::new(x, y),
        ));
    }

    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

pub fn rasterize_commands(
    commands: &[Command],
    dx: f32,
    scratch: &mut Scratch,
    buf: &mut Vec<u8>,
) -> GlyphBitmap {
    rasterize_commands_xy(commands, dx, 0.0, scratch, buf)
}

/// Rasterizes path commands with both horizontal (`dx`) and vertical (`dy`) subpixel phase shifts.
pub fn rasterize_commands_xy(
    commands: &[Command],
    dx: f32,
    dy: f32,
    scratch: &mut Scratch,
    buf: &mut Vec<u8>,
) -> GlyphBitmap {
    if commands.is_empty() {
        return GlyphBitmap::default();
    }
    let transform = if dx.abs() > 1e-6 || dy.abs() > 1e-6 {
        Some(Transform::translation(dx, dy))
    } else {
        None
    };
    let mut mask = Mask::with_scratch(commands, scratch);
    mask.format(Format::Alpha)
        .origin(Origin::BottomLeft)
        .transform(transform)
        .inspect(|fmt, w, h| {
            buf.clear();
            buf.resize(fmt.buffer_size(w, h), 0);
        });
    let placement = mask.render_into(buf, None);
    GlyphBitmap {
        left: placement.left,
        top: placement.top,
        width: placement.width,
        height: placement.height,
        data: buf.clone(),
    }
}

/// Counts differing pixels between two glyph bitmaps in their union coordinate space.
/// Returns `0` if and only if both bitmaps produce identical alpha coverage at every integer pixel.
pub fn bitmap_diff_pixels(a: &GlyphBitmap, b: &GlyphBitmap) -> usize {
    if a == b {
        return 0;
    }
    if a.width == 0 || a.height == 0 {
        return b.data.iter().filter(|&&v| v != 0).count();
    }
    if b.width == 0 || b.height == 0 {
        return a.data.iter().filter(|&&v| v != 0).count();
    }
    let a_x0 = a.left;
    let a_x1 = a.left + a.width as i32;
    let a_y1 = a.top;
    let a_y0 = a.top - a.height as i32;

    let b_x0 = b.left;
    let b_x1 = b.left + b.width as i32;
    let b_y1 = b.top;
    let b_y0 = b.top - b.height as i32;

    let x0 = a_x0.min(b_x0);
    let x1 = a_x1.max(b_x1);
    let y0 = a_y0.min(b_y0);
    let y1 = a_y1.max(b_y1);

    let mut diffs = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let va = if x >= a_x0 && x < a_x1 && y >= a_y0 && y < a_y1 {
                let row = (a_y1 - 1 - y) as usize;
                let col = (x - a_x0) as usize;
                a.data[row * a.width as usize + col]
            } else {
                0
            };
            let vb = if x >= b_x0 && x < b_x1 && y >= b_y0 && y < b_y1 {
                let row = (b_y1 - 1 - y) as usize;
                let col = (x - b_x0) as usize;
                b.data[row * b.width as usize + col]
            } else {
                0
            };
            if va != vb {
                diffs += 1;
            }
        }
    }
    diffs
}

/// Fast rasterization directly into reusable buffer (for timing benchmark).
#[inline]
pub fn rasterize_commands_into(
    commands: &[Command],
    dx: f32,
    scratch: &mut Scratch,
    buf: &mut Vec<u8>,
) -> (u32, u32) {
    if commands.is_empty() {
        return (0, 0);
    }
    let transform = if dx.abs() > 1e-6 {
        Some(Transform::translation(dx, 0.0))
    } else {
        None
    };
    let mut mask = Mask::with_scratch(commands, scratch);
    mask.format(Format::Alpha)
        .origin(Origin::BottomLeft)
        .transform(transform)
        .inspect(|fmt, w, h| {
            buf.clear();
            buf.resize(fmt.buffer_size(w, h), 0);
        });
    let placement = mask.render_into(buf, None);
    (placement.width, placement.height)
}

/// Exact same ink sum and contrast-energy formula as corpus_bench.c:
/// ink = sum(a), E = sum(a^2) / sum(a).
pub fn bitmap_ink_and_energy(bm: &GlyphBitmap) -> (f64, f64) {
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    for &px in &bm.data {
        let a = px as f64 / 255.0;
        sum += a;
        sum_sq += a * a;
    }
    let energy = if sum > 1e-6 { sum_sq / sum } else { 0.0 };
    (sum, energy)
}

/// Exact 1:1 port of corpus_bench.c count_open_counters().
/// Counts BOTH distinct 4-connected interior counter holes (< 128) AND total interior open pixel area.
pub fn count_open_counters(bm: &GlyphBitmap) -> (usize, usize) {
    let w = bm.width as usize;
    let h = bm.height as usize;
    if w <= 2 || h <= 2 || bm.data.len() < w * h {
        return (0, 0);
    }

    let pw = w + 2;
    let ph = h + 2;
    let mut vis = vec![0u8; pw * ph];
    let mut q: VecDeque<(usize, usize)> = VecDeque::with_capacity(pw * ph / 2);

    const DIRS: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

    // Pass 1: flood-fill exterior open pixels (< 128) from padded border
    vis[0] = 1;
    q.push_back((0, 0));
    while let Some((x, y)) = q.pop_front() {
        for (dx, dy) in DIRS {
            let nx = x as isize + dx;
            let ny = y as isize + dy;
            if nx < 0 || ny < 0 || nx >= pw as isize || ny >= ph as isize {
                continue;
            }
            let ux = nx as usize;
            let uy = ny as usize;
            let idx = uy * pw + ux;
            if vis[idx] != 0 {
                continue;
            }
            let cov = if ux >= 1 && ux <= w && uy >= 1 && uy <= h {
                bm.data[(uy - 1) * w + (ux - 1)]
            } else {
                0
            };
            if cov < 128 {
                vis[idx] = 1;
                q.push_back((ux, uy));
            }
        }
    }

    // Pass 2: count distinct 4-connected interior counter components
    let mut holes = 0usize;
    let mut area = 0usize;
    for y in 0..h {
        for x in 0..w {
            let p_idx = (y + 1) * pw + (x + 1);
            if bm.data[y * w + x] < 128 && vis[p_idx] == 0 {
                holes += 1;
                vis[p_idx] = 2;
                q.push_back((x, y));
                while let Some((cx, cy)) = q.pop_front() {
                    area += 1;
                    for (dx, dy) in DIRS {
                        let nx = cx as isize + dx;
                        let ny = cy as isize + dy;
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        let ux = nx as usize;
                        let uy = ny as usize;
                        let np_idx = (uy + 1) * pw + (ux + 1);
                        if vis[np_idx] != 0 {
                            continue;
                        }
                        if bm.data[uy * w + ux] < 128 {
                            vis[np_idx] = 2;
                            q.push_back((ux, uy));
                        }
                    }
                }
            }
        }
    }

    (holes, area)
}

/// Exact bearing + dimension CBox check (zero fudge), matching corpus_bench.c:
/// Verifies every non-zero rasterized pixel lies inside
/// [floor(cbox.min_x)..ceil(cbox.max_x)] x [floor(cbox.min_y)..ceil(cbox.max_y)].
pub fn check_exact_bearing_cbox_clip(
    bm: &GlyphBitmap,
    cbox: Option<(f32, f32, f32, f32)>,
) -> usize {
    let Some((c_min_x, c_min_y, c_max_x, c_max_y)) = cbox else {
        return 0;
    };
    let w = bm.width as usize;
    let h = bm.height as usize;
    if w == 0 || h == 0 || bm.data.len() < w * h {
        return 0;
    }

    let mut min_x = w as i32;
    let mut max_x = -1i32;
    let mut min_y = h as i32;
    let mut max_y = -1i32;

    for y in 0..h {
        let row = &bm.data[y * w..(y + 1) * w];
        for (x, &v) in row.iter().enumerate() {
            if v > 0 {
                let xi = x as i32;
                let yi = y as i32;
                if xi < min_x {
                    min_x = xi;
                }
                if xi > max_x {
                    max_x = xi;
                }
                if yi < min_y {
                    min_y = yi;
                }
                if yi > max_y {
                    max_y = yi;
                }
            }
        }
    }
    if max_x < 0 {
        return 0;
    }

    let bmp_x0 = bm.left + min_x;
    let bmp_x1 = bm.left + max_x + 1;
    let bmp_y1 = bm.top - min_y;
    let bmp_y0 = bm.top - (max_y + 1);

    let m_x0 = (c_min_x as f64).floor() as i32;
    let m_x1 = (c_max_x as f64).ceil() as i32;
    let m_y0 = (c_min_y as f64).floor() as i32;
    let m_y1 = (c_max_y as f64).ceil() as i32;

    if bmp_x0 < m_x0 || bmp_x1 > m_x1 || bmp_y0 < m_y0 || bmp_y1 > m_y1 {
        1
    } else {
        0
    }
}
