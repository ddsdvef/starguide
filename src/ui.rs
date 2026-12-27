//! 星图界面 / HUD 的**纯布局与命中测试**（不依赖 mod_api，可 `cargo test`）。
//!
//! `lib.rs` 的绘制代码只负责：拿 `ChartLayout` → 按 rect 画；把点击坐标喂给
//! `hit_chart()` → 得到 `Hit`。这样「手机竖屏 / 横屏 / 小屏 / 拇指区」这些麻烦事
//! 都能在单测里盯住（按钮 ≥ 44 GUI px、节点不越界、抽屉不挡画布）。

#![allow(dead_code)] // hit_chart / Hit 留给 HUD 与单测，当前由 widgets 接管点击

/// GUI 像素矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.right() && py < self.bottom()
    }
    pub fn grow(&self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }
}

/// 触屏最小可点尺寸（GUI px）。
pub const MIN_TOUCH: f32 = 44.0;
const MARGIN: f32 = 6.0;
const TOP_H: f32 = 26.0;
const CHIP_H: f32 = 22.0;
const CHIP_GAP: f32 = 4.0;
const BTN_GAP: f32 = 6.0;
const CANVAS_PAD: f32 = 22.0;

/// HUD 追踪层放在哪一角。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// HUD 追踪层的矩形：紧凑模式 1 行，否则 3 行（标题 + 当前步 + 提示）。
pub fn hud_tracker(size: [f32; 2], corner: Corner, compact: bool, scale: f32) -> Rect {
    let s = if scale.is_finite() { scale.clamp(0.75, 2.0) } else { 1.0 };
    let lines = if compact { 1.0 } else { 3.0 };
    let w = (150.0 * s).min(size[0] - MARGIN * 2.0).max(60.0);
    let h = (lines * 10.0 + 8.0) * s;
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => 4.0,
        Corner::TopRight | Corner::BottomRight => size[0] - w - 4.0,
    };
    let y = match corner {
        Corner::BottomLeft | Corner::BottomRight => size[1] - h - 4.0,
        _ => 4.0,
    };
    Rect::new(x, y, w, h)
}

/// 星图屏布局。`nodes` 是当前章节的星座节点（0..1 归一化坐标；缺省用环形）。
#[derive(Clone, Debug, PartialEq)]
pub struct ChartLayout {
    pub portrait: bool,
    pub top_bar: Rect,
    /// 章节 chip（横向可溢出：绘制要按 `top_bar` 裁剪，命中只认可见部分）
    pub chips: Vec<Rect>,
    pub canvas: Rect,
    pub detail: Rect,
    /// `[追踪, 提示, 合成配方]`（三选一领奖时第三个换成「领取」）
    pub buttons: Vec<Rect>,
    /// 节点像素坐标（与 nodes 一一对应）
    pub node_pos: Vec<(f32, f32)>,
}

/// 点击命中的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Chip(usize),
    Node(usize),
    Button(usize),
    Detail,
    Canvas,
    None,
}

pub fn star_chart(size: [f32; 2], chapter_count: usize, nodes: &[[f32; 2]]) -> ChartLayout {
    let [w, h] = size;
    let portrait = h >= w;

    let top_bar = Rect::new(MARGIN, MARGIN, (w - MARGIN * 2.0).max(10.0), TOP_H);

    // 章节 chip：能放下就等宽铺满；放不下就保持 MIN_TOUCH 宽并横向溢出（top_bar 裁剪）
    let n = chapter_count.max(1) as f32;
    let avail = top_bar.w - CHIP_GAP * (n - 1.0);
    let chip_w = (avail / n).max(MIN_TOUCH);
    let chips: Vec<Rect> = (0..chapter_count)
        .map(|i| {
            Rect::new(
                top_bar.x + i as f32 * (chip_w + CHIP_GAP),
                top_bar.y + (TOP_H - CHIP_H) * 0.5,
                chip_w,
                CHIP_H,
            )
        })
        .collect();

    let body_y = top_bar.bottom() + 4.0;
    let body_h = (h - body_y - MARGIN).max(40.0);

    let (canvas, detail) = if portrait {
        // 先估算按钮横排够不够宽；不够就要竖排 3 个，此时抽屉必须更高
        let inner_pre = (w - MARGIN * 2.0 - 16.0).max(10.0);
        let row_pre = (inner_pre - BTN_GAP * 2.0) / 3.0;
        let min_detail_h = if row_pre < MIN_TOUCH {
            3.0 * (MIN_TOUCH + 2.0) + 12.0
        } else {
            MIN_TOUCH + 26.0
        };
        let detail_h = (h * 0.42).clamp(min_detail_h, (body_h * 0.66).max(min_detail_h)).min(body_h);
        let detail = Rect::new(MARGIN, h - MARGIN - detail_h, (w - MARGIN * 2.0).max(10.0), detail_h);
        let canvas = Rect::new(
            MARGIN,
            body_y,
            (w - MARGIN * 2.0).max(10.0),
            (detail.y - body_y - 4.0).max(20.0),
        );
        (canvas, detail)
    } else {
        let detail_w = (w * 0.38).clamp(180.0, 320.0).min((w - MARGIN * 3.0).max(10.0));
        let detail = Rect::new(w - MARGIN - detail_w, body_y, detail_w, body_h);
        let canvas = Rect::new(
            MARGIN,
            body_y,
            (detail.x - MARGIN - 4.0).max(20.0),
            body_h,
        );
        (canvas, detail)
    };

    // 节点：归一化坐标 → 画布内（留 CANVAS_PAD，避免贴边）
    let node_pos: Vec<(f32, f32)> = if nodes.is_empty() {
        Vec::new()
    } else {
        nodes
            .iter()
            .map(|p| {
                let x = canvas.x + CANVAS_PAD + p[0].clamp(0.0, 1.0) * (canvas.w - CANVAS_PAD * 2.0).max(1.0);
                let y = canvas.y + CANVAS_PAD + p[1].clamp(0.0, 1.0) * (canvas.h - CANVAS_PAD * 2.0).max(1.0);
                (x, y)
            })
            .collect()
    };

    // 详情抽屉底部的三个按钮（横排；每个都 ≥ MIN_TOUCH，太窄就竖排）
    let inner_w = (detail.w - 16.0).max(10.0);
    let row_w = (inner_w - BTN_GAP * 2.0) / 3.0;
    let mut buttons = Vec::new();
    if row_w >= MIN_TOUCH {
        let y = detail.bottom() - MIN_TOUCH - 6.0;
        for i in 0..3 {
            buttons.push(Rect::new(
                detail.x + 8.0 + i as f32 * (row_w + BTN_GAP),
                y,
                row_w,
                MIN_TOUCH,
            ));
        }
    } else {
        for i in 0..3 {
            let y = detail.bottom() - 6.0 - (3 - i) as f32 * (MIN_TOUCH + 2.0);
            buttons.push(Rect::new(detail.x + 8.0, y, inner_w, MIN_TOUCH));
        }
    }

    ChartLayout { portrait, top_bar, chips, canvas, detail, buttons, node_pos }
}

/// 命中测试。`node_radius` 是节点的可点半径（建议 ≥ 16）。
pub fn hit_chart(layout: &ChartLayout, px: f32, py: f32, node_radius: f32) -> Hit {
    // 1) 详情抽屉里的按钮最优先（拇指区）
    for (i, b) in layout.buttons.iter().enumerate() {
        if b.contains(px, py) {
            return Hit::Button(i);
        }
    }
    // 2) 章节 chip：只有落在 top_bar 里的部分可点（溢出的那条不可点）
    if layout.top_bar.contains(px, py) {
        for (i, c) in layout.chips.iter().enumerate() {
            if c.contains(px, py) {
                return Hit::Chip(i);
            }
        }
        return Hit::None;
    }
    // 3) 画布节点（圆形命中，带最小半径）
    if layout.canvas.contains(px, py) {
        let r = node_radius.max(16.0);
        for (i, (nx, ny)) in layout.node_pos.iter().enumerate() {
            let (dx, dy) = (px - *nx, py - *ny);
            if dx * dx + dy * dy <= r * r {
                return Hit::Node(i);
            }
        }
        return Hit::Canvas;
    }
    // 4) 抽屉其它区域
    if layout.detail.contains(px, py) {
        return Hit::Detail;
    }
    Hit::None
}

/// 详情抽屉里的文字行：从抽屉顶部往下排，不压到按钮。
///
/// 返回的每行高 `row_h`、行间 2 像素；放不下就少给几行（宁可少画，也不叠成一团）。
pub fn detail_rows(detail: Rect, buttons_top: f32, count: usize, row_h: f32) -> Vec<Rect> {
    let x = detail.x + 8.0;
    let w = (detail.w - 16.0).max(10.0);
    let top = detail.y + 6.0;
    let bottom = (buttons_top - 4.0).max(top);
    let mut out = Vec::new();
    let mut y = top;
    for _ in 0..count {
        if y + row_h > bottom {
            break;
        }
        out.push(Rect::new(x, y, w, row_h));
        y += row_h + 2.0;
    }
    out
}

/// 星座连线上的点（每个点画一个小方块就是点线）。
pub fn edge_dots(a: (f32, f32), b: (f32, f32), steps: usize) -> Vec<(f32, f32)> {
    let n = steps.max(1);
    (1..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        })
        .collect()
}

/// 节点按钮的方框：以节点为中心，夹在画布内（不会溢出到抽屉上）。
pub fn node_rect(pos: (f32, f32), size: [f32; 2], canvas: Rect) -> Rect {
    let w = size[0].min(canvas.w).max(1.0);
    let h = size[1].min(canvas.h).max(1.0);
    let max_x = (canvas.x + canvas.w - w).max(canvas.x);
    let max_y = (canvas.y + canvas.h - h).max(canvas.y);
    let x = (pos.0 - w * 0.5).clamp(canvas.x, max_x);
    let y = (pos.1 - h * 0.5).clamp(canvas.y, max_y);
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODES: [[f32; 2]; 5] = [
        [0.16, 0.66],
        [0.32, 0.42],
        [0.48, 0.60],
        [0.64, 0.34],
        [0.82, 0.50],
    ];

    #[test]
    fn portrait_layout_keeps_touch_targets() {
        let l = star_chart([360.0, 640.0], 7, &NODES);
        assert!(l.portrait);
        assert_eq!(l.buttons.len(), 3);
        for b in &l.buttons {
            assert!(b.h >= MIN_TOUCH, "button height {} < {MIN_TOUCH}", b.h);
            assert!(b.w >= MIN_TOUCH, "button width {} < {MIN_TOUCH}", b.w);
            assert!(b.bottom() <= l.detail.bottom(), "button inside detail");
        }
        assert_eq!(l.chips.len(), 7);
        assert_eq!(l.node_pos.len(), 5);
        for (x, y) in &l.node_pos {
            assert!(l.canvas.contains(*x, *y), "node ({x},{y}) inside canvas {:?}", l.canvas);
        }
        assert!(l.canvas.bottom() <= l.detail.y, "detail must not cover canvas");
    }

    #[test]
    fn landscape_splits_canvas_and_detail() {
        let l = star_chart([640.0, 360.0], 7, &NODES);
        assert!(!l.portrait);
        assert!(l.detail.x >= l.canvas.right(), "detail on the right");
        for b in &l.buttons {
            assert!(b.h >= MIN_TOUCH);
            assert!(b.w >= MIN_TOUCH, "landscape buttons stay tappable ({})", b.w);
        }
        for (x, y) in &l.node_pos {
            assert!(l.canvas.contains(*x, *y));
        }
    }

    #[test]
    fn tiny_screen_stacks_buttons_and_scrolls_chips() {
        // 320×480：chip 溢出 top_bar（保持 44 宽），详情按钮横排仍 ≥ 44
        let l = star_chart([320.0, 480.0], 7, &NODES);
        assert_eq!(l.chips.len(), 7);
        assert!(l.chips[0].w >= MIN_TOUCH);
        assert!(l.chips.last().unwrap().right() > l.top_bar.right(), "chips overflow → clipped");
        for b in &l.buttons {
            assert!(b.h >= MIN_TOUCH && b.w >= MIN_TOUCH);
        }
        // 极窄：按钮改为竖排，仍 ≥ 44 高
        let narrow = star_chart([120.0, 300.0], 7, &NODES);
        assert_eq!(narrow.buttons.len(), 3);
        for b in &narrow.buttons {
            assert!(b.h >= MIN_TOUCH);
        }
        assert!(narrow.buttons[0].y < narrow.buttons[1].y, "stacked vertically");
    }

    #[test]
    fn hit_testing_priorities() {
        let l = star_chart([360.0, 640.0], 7, &NODES);
        let (nx, ny) = l.node_pos[2];
        assert_eq!(hit_chart(&l, nx, ny, 18.0), Hit::Node(2));

        let (bx, by) = l.buttons[1].center();
        assert_eq!(hit_chart(&l, bx, by, 18.0), Hit::Button(1));

        let (cx, cy) = l.chips[0].center();
        assert_eq!(hit_chart(&l, cx, cy, 18.0), Hit::Chip(0));

        // 画布空白处
        let empty = (l.canvas.x + 2.0, l.canvas.y + 2.0);
        assert_eq!(hit_chart(&l, empty.0, empty.1, 18.0), Hit::Canvas);

        // 屏幕外 / 边缘
        assert_eq!(hit_chart(&l, -1.0, -1.0, 18.0), Hit::None);
    }

    #[test]
    fn hud_tracker_corners_and_scale() {
        let tl = hud_tracker([360.0, 640.0], Corner::TopLeft, false, 1.0);
        assert_eq!((tl.x, tl.y), (4.0, 4.0));
        assert!(tl.h > 30.0, "3 lines");

        let tr = hud_tracker([360.0, 640.0], Corner::TopRight, true, 1.0);
        assert!(tr.right() <= 360.0 - 3.0);
        assert!(tr.h < tl.h, "compact is one line");

        let bl = hud_tracker([360.0, 640.0], Corner::BottomLeft, false, 1.0);
        assert!(bl.bottom() <= 640.0 - 3.0);

        let big = hud_tracker([360.0, 640.0], Corner::TopLeft, false, 1.5);
        assert!(big.w > tl.w && big.h > tl.h);

        // 畸形输入不炸
        let bad = hud_tracker([360.0, 640.0], Corner::TopLeft, false, f32::NAN);
        assert!(bad.w.is_finite() && bad.h.is_finite());
    }

    #[test]
    fn detail_rows_stop_before_the_buttons() {
        let l = star_chart([360.0, 640.0], 7, &NODES);
        let top = l.buttons.first().map(|b| b.y).unwrap_or(l.detail.bottom());
        let rows = detail_rows(l.detail, top, 8, 18.0);
        assert!(!rows.is_empty(), "at least the title row fits");
        for r in &rows {
            assert!(r.y >= l.detail.y, "inside detail");
            assert!(r.bottom() <= top - 3.0, "never overlaps the buttons");
            assert!(r.x >= l.detail.x && r.right() <= l.detail.right() + 0.01);
        }
        // 行与行不重叠
        for w in rows.windows(2) {
            assert!(w[0].bottom() <= w[1].y, "rows must not overlap");
        }
        // 要得少就给得少
        assert!(detail_rows(l.detail, top, 1, 18.0).len() == 1);
    }

    #[test]
    fn edge_dots_walk_from_a_to_b() {
        let dots = edge_dots((0.0, 0.0), (10.0, 0.0), 5);
        assert_eq!(dots.len(), 4, "endpoints are the nodes themselves");
        assert_eq!(dots[0], (2.0, 0.0));
        assert_eq!(dots[3], (8.0, 0.0));
        assert!(edge_dots((1.0, 1.0), (1.0, 1.0), 3).iter().all(|d| *d == (1.0, 1.0)));
        assert!(edge_dots((0.0, 0.0), (1.0, 1.0), 0).len() == 0, "steps 0 = nothing to draw");
    }

    #[test]
    fn node_rect_stays_inside_the_canvas() {
        let l = star_chart([360.0, 640.0], 7, &NODES);
        for (x, y) in &l.node_pos {
            let r = node_rect((*x, *y), [34.0, 20.0], l.canvas);
            assert!(r.x >= l.canvas.x - 0.001 && r.right() <= l.canvas.right() + 0.001, "{r:?} in {:?}", l.canvas);
            assert!(r.y >= l.canvas.y - 0.001 && r.bottom() <= l.canvas.bottom() + 0.001);
            assert_eq!((r.w, r.h), (34.0, 20.0));
        }
        // 拿到屏幕外的坐标也夹回画布
        let r = node_rect((-50.0, -50.0), [34.0, 20.0], l.canvas);
        assert_eq!((r.x, r.y), (l.canvas.x, l.canvas.y));
    }
}
