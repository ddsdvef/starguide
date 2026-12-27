//! 星图界面的视觉主题与纯布局（不依赖 mod_api，可 `cargo test`）。
//!
//! 设计基调「深空星盘」：
//! - 深蓝紫到墨黑的渐变夜空底，点缀固定伪随机星点与细十字星；
//! - 每宿有自己的主题色（启明金、炉火橙、深脉蓝、荒径绿、星烬红、终焉紫、星海青），
//!   连线、光晕、选中框、进度条全部跟随当前宿的颜色；
//! - 卡片式面板：深色半透明底 + 1px 主题描边 + 顶部高光亮边；
//! - 按钮有默认 / 悬停 / 禁用 / 主行动四态。
//!
//! 所有可点区域都由这里的函数算出来，绘制和点击共用同一份矩形，不会出现「看着在这、点着在那」。

pub const MARGIN: f32 = 8.0;
pub const HEADER_H: f32 = 46.0;
pub const TABS_Y: f32 = 58.0;
pub const TABS_H: f32 = 24.0;
pub const CHIPS_H: f32 = 24.0;
pub const BTN_H: f32 = 24.0;
pub const ROW_H: f32 = 40.0;

/// 五个分页。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Chart,
    Bounty,
    Boon,
    Shop,
    Compendium,
}

pub const TABS: [Tab; 5] = [Tab::Chart, Tab::Bounty, Tab::Boon, Tab::Shop, Tab::Compendium];

pub fn tab_label_key(tab: Tab) -> &'static str {
    match tab {
        Tab::Chart => "starguide.ui.title",
        Tab::Bounty => "starguide.ui.bounty",
        Tab::Boon => "starguide.ui.boons",
        Tab::Shop => "starguide.ui.shop",
        Tab::Compendium => "starguide.ui.compendium",
    }
}

/// 每宿的主题色（不透明 RGB，alpha 通过 `with_alpha` 组合）。
/// 顺序与 `pack_gen::CHAPTERS` 一致：启明 / 炉火 / 深脉 / 荒径 / 星烬 / 终焉之门 / 星海。
pub const CHAPTER_RGB: [u32; 7] = [
    0xFFD966, // 启明 · 晨曦金
    0xFF9E5A, // 炉火 · 炉火橙
    0x5BC8FF, // 深脉 · 晶蓝
    0x6EE7A8, // 荒径 · 苍翠
    0xFF6B6B, // 星烬 · 绯红
    0xC98BFF, // 终焉之门 · 末影紫
    0x7CF3E8, // 星海 · 星青
];

pub fn chapter_rgb(chapter: usize) -> u32 {
    CHAPTER_RGB.get(chapter).copied().unwrap_or(0xFFD966)
}

/// 把 RGB 与透明度（0.0..=1.0）拼成 straight-alpha ARGB。
pub fn rgba(rgb: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (a << 24) | (rgb & 0x00FF_FFFF)
}

/// 状态色：未解锁 / 进行中 / 已完成。
pub fn state_color(done: bool, active: bool) -> u32 {
    if done {
        0xFFD966
    } else if active {
        0x7FD4FF
    } else {
        0x5A6478
    }
}

/// 按钮背景与描边色（mode: 0=普通 1=主行动 2=禁用）。
pub fn button_colors(hover: bool, mode: u8) -> (u32, u32, u32) {
    match mode {
        2 => (rgba(0x222838, 0.75), rgba(0x3A4258, 0.6), 0xFF6B_7288),
        1 => {
            if hover {
                (rgba(0x4A5BFF, 0.85), 0xCC_FFD966, 0xFF_FF_FFFF)
            } else {
                (rgba(0x343E9E, 0.85), rgba(0x7FD4FF, 0.65), 0xFF_F0F6FF)
            }
        }
        _ => {
            if hover {
                (rgba(0x2C3A68, 0.92), rgba(0x7FD4FF, 0.85), 0xFF_FFFFFF)
            } else {
                (rgba(0x182038, 0.88), rgba(0x5C7AC8, 0.45), 0xFF_D8E4FF)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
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
}

/// 整个星图屏的骨架矩形。
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenLayout {
    pub portrait: bool,
    pub header: Rect,
    pub tabs: Vec<Rect>,
    /// 分页主体区域（含边距之内，底部留出关闭栏）
    pub body: Rect,
    pub close: Rect,
    pub hint_key: Rect,
}

pub fn screen(size: [f32; 2]) -> ScreenLayout {
    let [w, h] = size;
    let portrait = w < h;
    let bw = (w - MARGIN * 2.0).max(40.0);

    // 顶部标题 + 4 个统计胶囊放在 header 内
    let header = Rect::new(MARGIN, MARGIN, bw, HEADER_H);

    // 5 个分页页签：等宽铺满一行；极窄屏也保证互不重叠
    let gap = 4.0;
    let tw = ((bw - gap * 4.0) / 5.0).max(20.0);
    let tabs: Vec<Rect> = (0..5)
        .map(|i| Rect::new(MARGIN + i as f32 * (tw + gap), TABS_Y, tw, TABS_H))
        .collect();

    // 底部固定一个关闭栏（右侧放提示小字）
    let close_w = 86.0f32.min(bw * 0.4).max(48.0);
    let close = Rect::new(MARGIN + bw - close_w, h - MARGIN - BTN_H, close_w, BTN_H);
    let hint_key = Rect::new(MARGIN, close.y, (close.x - MARGIN - 6.0).max(0.0), BTN_H);

    let body_top = TABS_Y + TABS_H + 6.0;
    let body = Rect::new(
        MARGIN,
        body_top,
        bw,
        (close.y - body_top - 6.0).max(40.0),
    );

    ScreenLayout { portrait, header, tabs, body, close, hint_key }
}

/// 章节胶囊条（星图页顶部 7 个胶囊，带「上一章/下一章」箭头在小屏时不需要——
/// 7 个胶囊等宽铺满，每个胶囊里只写两字宿名 + 点亮小圆点）。
pub fn chapter_chips(body: Rect) -> Vec<Rect> {
    let gap = 3.0;
    let cw = ((body.w - gap * 6.0) / 7.0).max(14.0);
    (0..7)
        .map(|i| Rect::new(body.x + i as f32 * (cw + gap), body.y, cw, CHIPS_H))
        .collect()
}

/// 星图页的画布与详情卡（横屏左画布右详情；竖屏上画布下详情）。
pub fn chart_panels(body: Rect) -> (Rect, Rect) {
    let top = body.y + CHIPS_H + 6.0;
    let bottom = body.bottom();
    let bh = (bottom - top).max(30.0);
    let portrait = body.w < body.h * 0.95;
    if portrait {
        let detail_h = (bh * 0.46).clamp(96.0, bh * 0.64);
        let detail = Rect::new(body.x, bottom - detail_h, body.w, detail_h);
        let canvas = Rect::new(body.x, top, body.w, (detail.y - top - 6.0).max(24.0));
        (canvas, detail)
    } else {
        let detail_w = (body.w * 0.40).clamp(190.0, 340.0).min((body.w * 0.55).max(80.0));
        let detail = Rect::new(body.right() - detail_w, top, detail_w, bh);
        let canvas = Rect::new(body.x, top, (detail.x - body.x - 8.0).max(30.0), bh);
        (canvas, detail)
    }
}

/// 把 0..1 的节点归一化坐标映射到画布（四周留出星星半径 + 标签的位置）。
pub fn map_nodes(canvas: Rect, nodes: &[[f32; 2]]) -> Vec<(f32, f32)> {
    let pad_x = 36.0f32.min(canvas.w * 0.14);
    let pad_top = 26.0f32.min(canvas.h * 0.22);
    let pad_bot = 34.0f32.min(canvas.h * 0.28);
    let inner_w = (canvas.w - pad_x * 2.0).max(1.0);
    let inner_h = (canvas.h - pad_top - pad_bot).max(1.0);
    nodes
        .iter()
        .map(|p| {
            let x = canvas.x + pad_x + p[0].clamp(0.0, 1.0) * inner_w;
            let y = canvas.y + pad_top + p[1].clamp(0.0, 1.0) * inner_h;
            (x, y)
        })
        .collect()
}

/// 节点圆盘半径：按画布大小自适应，保证节点之间不挤在一起。
pub fn node_radius(canvas: Rect) -> f32 {
    (canvas.w.min(canvas.h) * 0.085).clamp(10.0, 20.0)
}

/// 详情卡底部的操作按钮（横排 3 个或窄屏 2+1，统一一行 3 个：追踪 / 提示 / 任务书? 第3个留给主行动）。
pub fn detail_actions(detail: Rect) -> Vec<Rect> {
    let gap = 6.0;
    let bw = ((detail.w - 16.0 - gap * 2.0) / 3.0).max(20.0);
    let y = detail.bottom() - BTN_H - 7.0;
    (0..3)
        .map(|i| Rect::new(detail.x + 8.0 + i as f32 * (bw + gap), y, bw, BTN_H))
        .collect()
}

/// 通用卡片列表（委托 / 星辉 / 商店 / 图鉴）的单行矩形序列，带滚动偏移。
/// 自动跳过完全在 `view` 之外的行（裁剪内也只画可见部分）。
pub fn list_rows(view: Rect, count: usize, row_h: f32, scroll: f32) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut y = view.y - scroll.max(0.0);
    for _ in 0..count {
        if y + row_h <= view.y + 0.01 || y >= view.bottom() - 0.01 {
            y += row_h + 6.0;
            continue;
        }
        out.push(Rect::new(view.x, y, view.w, row_h));
        y += row_h + 6.0;
    }
    out
}

/// 列表内容总高度（决定最大滚动量）。
pub fn list_height(count: usize, row_h: f32) -> f32 {
    if count == 0 {
        0.0
    } else {
        count as f32 * (row_h + 6.0) - 6.0
    }
}

pub fn max_scroll(view: Rect, count: usize, row_h: f32) -> f32 {
    (list_height(count, row_h) - view.h).max(0.0)
}

/// 四角星（十字星芒）的四个顶点坐标——画一个细长的竖菱形 + 横菱形即可拼成四角星。
pub fn star_spikes(cx: f32, cy: f32, r: f32, inner_ratio: f32) -> ([[f32; 2]; 4], [[f32; 2]; 4]) {
    let inner = (r * inner_ratio).clamp(0.6, r);
    // 按顺序环绕：顶点 → 右内点 → 右顶点 → 右下内点 … 取其中 4 点会绕错，所以用两个细菱形
    // 竖菱形：[cx,cy-r] [cx+inner,cy] [cx,cy+r] [cx-inner,cy]
    // 横菱形：[cx-r,cy] [cx,cy+inner] [cx+r,cy] [cx,cy-inner] —— 注意 quad 顶点必须按环绕顺序
    let v = [[cx, cy - r], [cx + inner, cy], [cx, cy + r], [cx - inner, cy]];
    let h = [[cx - r, cy], [cx, cy - inner], [cx + r, cy], [cx, cy + inner]];
    (v, h)
}

pub fn diamond_pts(cx: f32, cy: f32, rx: f32, ry: f32) -> [[f32; 2]; 4] {
    [[cx, cy - ry], [cx + rx, cy], [cx, cy + ry], [cx - rx, cy]]
}

/// 线段加粗后的平行四边形四个顶点（环绕顺序），用来画斜向星座连线。
pub fn thick_segment(a: (f32, f32), b: (f32, f32), half_w: f32) -> Option<[[f32; 2]; 4]> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.001 {
        return None;
    }
    let nx = -dy / len * half_w;
    let ny = dx / len * half_w;
    Some([
        [a.0 + nx, a.1 + ny],
        [b.0 + nx, b.1 + ny],
        [b.0 - nx, b.1 - ny],
        [a.0 - nx, a.1 - ny],
    ])
}

/// 固定伪随机星点（归一化坐标 + 亮度 + 大小档位），生成一次就固定，画面不闪。
pub fn starfield(seed: u64, count: usize) -> Vec<(f32, f32, f32, u8)> {
    let mut out = Vec::with_capacity(count);
    let mut s = seed | 1;
    for _ in 0..count {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let x = ((s >> 11) % 1000) as f32 / 1000.0;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let y = ((s >> 11) % 1000) as f32 / 1000.0;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let b = 0.25 + ((s >> 40) % 70) as f32 / 100.0;
        let tier = ((s >> 48) % 7) as u8;
        out.push((x, y, b, tier));
    }
    out
}

/// 目标图标：给任务目标物一个代表物品 id（用于详情卡画物品图标）。
pub fn target_icon(target: &str) -> &'static str {
    match target {
        "minecraft:logs" => "minecraft:oak_log",
        "minecraft:base_stone_overworld" => "minecraft:stone",
        "starguide:bounty_hostiles" => "minecraft:zombie_head",
        "starguide:food" => "minecraft:apple",
        "starguide:iron_armor" => "minecraft:iron_chestplate",
        "starguide:netherite_armor" => "minecraft:netherite_chestplate",
        "starguide:wilds_biomes" => "minecraft:grass_block",
        "starguide:compendium_biomes" => "minecraft:grass_block",
        "starguide:compendium_blocks" => "minecraft:stone",
        "starguide:compendium_mobs" => "minecraft:zombie_spawn_egg",
        "starguide:compendium_items" => "minecraft:chest",
        "minecraft:wheat" => "minecraft:wheat",
        "minecraft:oak_log" => "minecraft:oak_log",
        "minecraft:iron_ingot" => "minecraft:iron_ingot",
        "minecraft:diamond" => "minecraft:diamond",
        _ => "minecraft:paper",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_layout_fits_portrait_and_landscape() {
        for size in [[360.0, 640.0], [640.0, 360.0], [800.0, 480.0], [320.0, 480.0]] {
            let s = screen(size);
            assert_eq!(s.tabs.len(), 5);
            for pair in s.tabs.windows(2) {
                assert!(pair[0].right() <= pair[1].x, "tabs must not overlap");
            }
            assert!(s.tabs[4].right() <= size[0] + 0.01);
            assert!(s.body.h >= 40.0);
            assert!(s.close.bottom() <= size[1] - MARGIN + 0.01);
            assert!(s.close.x >= s.hint_key.right(), "hint text left of close button");

            let chips = chapter_chips(s.body);
            assert_eq!(chips.len(), 7);
            for pair in chips.windows(2) {
                assert!(pair[0].right() <= pair[1].x + 0.01);
            }
            let (canvas, detail) = chart_panels(s.body);
            assert!(canvas.h > 15.0);
            assert!(detail.h > 20.0);
            assert!(detail.bottom() <= s.body.bottom() + 0.01);
            let acts = detail_actions(detail);
            for a in &acts {
                assert!(a.bottom() <= detail.bottom() + 0.01);
            }
            for pair in acts.windows(2) {
                assert!(pair[0].right() <= pair[1].x + 0.01, "detail buttons don't overlap");
            }
        }
    }

    #[test]
    fn nodes_stay_inside_canvas_and_segment_geometry_valid() {
        let nodes = [[0.16, 0.66], [0.5, 0.3], [0.84, 0.6]];
        for size in [[400.0, 200.0], [200.0, 120.0]] {
            let c = Rect::new(0.0, 0.0, size[0], size[1]);
            let pos = map_nodes(c, &nodes);
            let r = node_radius(c);
            for (x, y) in &pos {
                assert!(*x - r >= c.x - 0.01 && *x + r <= c.right() + 0.01);
                assert!(*y - r >= c.y - 0.01 && *y + r <= c.bottom() + 0.01);
            }
        }
        assert!(thick_segment((1.0, 1.0), (1.0, 1.0), 2.0).is_none());
        let seg = thick_segment((0.0, 0.0), (10.0, 0.0), 2.0).unwrap();
        assert_eq!(seg, [[0.0, 2.0], [10.0, 2.0], [10.0, -2.0], [0.0, -2.0]]);
        let (v, h) = star_spikes(5.0, 5.0, 10.0, 0.25);
        assert_eq!(v[0], [5.0, -5.0]);
        assert_eq!(h[2], [15.0, 5.0]);
    }

    #[test]
    fn starfield_is_deterministic_and_in_bounds() {
        let a = starfield(42, 100);
        let b = starfield(42, 100);
        assert_eq!(a, b);
        assert!(a.iter().all(|(x, y, br, _)| *x >= 0.0 && *x <= 1.0 && *y >= 0.0 && *y <= 1.0 && *br > 0.0 && *br <= 1.0));
    }

    #[test]
    fn list_rows_never_draw_outside_view_and_scroll_clamps() {
        let view = Rect::new(10.0, 100.0, 300.0, 120.0);
        let max = max_scroll(view, 20, ROW_H);
        assert!(max > 0.0);
        for scroll in [0.0, 40.0, max, max * 2.0] {
            for r in list_rows(view, 20, ROW_H, scroll) {
                // 行是完整格子：允许最上面一行被裁剪框裁掉上半部，但不能完全在 view 外
                assert!(r.bottom() > view.y && r.y < view.bottom());
            }
        }
        assert_eq!(max_scroll(view, 1, ROW_H), 0.0);
    }
}
