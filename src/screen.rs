//! 星图屏的视觉实现（客户端绘制 + 命中响应 + 触摸滚动）。
//!
//! 布局与配色来自 `ui_theme`；所有点击只往服务端发 `/starguide …` 命令（不伪造进度），
//! 或做纯客户端的页签/选中切换。列表支持手指拖动、鼠标滚轮与方向键滚动，裁剪框外按钮不可点。

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use mod_api::*;

use crate::{
    Act, Starguide, boons, bounty, chart, compendium, compendium_gen, describe, engine, pack_gen,
    quest, shop, state::PlayerState, ui_theme, ui_theme::*,
};

// ---------------------------------------------------------------------------
// 触摸拖动状态（手机手指拖动 = 拖动列表；拖动超过阈值不触发点击）
// ---------------------------------------------------------------------------

struct DragState {
    start_y: f32,
    last_dy: f32,
    scroll0: f32,
    dragged: bool,
    pressed_y: f32,
    pressed_x: f32,
}

static DRAG: Mutex<Option<DragState>> = Mutex::new(None);

pub(crate) fn pointer_down(x: f32, y: f32) {
    let sc = crate::ui().lock().ok().map(|u| u.scroll).unwrap_or(0.0);
    if let Ok(mut g) = DRAG.lock() {
        *g = Some(DragState { start_y: y, last_dy: 0.0, scroll0: sc, dragged: false, pressed_x: x, pressed_y: y });
    }
    // 页签 / 章节胶囊 / 关闭键：按下立即响应（手感干脆）；列表项在松手时响应（区分滚动拖动）
    let instant = crate::ui().lock().ok().and_then(|u| {
        u.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a)
    });
    if let Some(a) = instant {
        if matches!(a, Act::Tab(_) | Act::Chip(_) | Act::Close | Act::CompKind(_) | Act::BoonSelect(_)) {
            pointer_click_immediate(x, y);
        }
    }
}

pub(crate) fn pointer_drag(_dx: f32, dy: f32) {
    if let Ok(mut g) = DRAG.lock() {
        if let Some(p) = g.as_mut() {
            let total_dy = (p.start_y + dy * 0.0) - p.start_y; // 用 last_dy 累计（增量）
            let _ = total_dy;
            p.last_dy += dy;
            let total = p.last_dy;
            if total.abs() > 7.0 {
                p.dragged = true;
            }
            if p.dragged {
                if let Ok(mut u) = crate::ui().lock() {
                    u.scroll = (p.scroll0 - total).max(0.0);
                }
            }
        }
    }
}

/// 松手：如果本次是「点击」（没有拖动超过阈值），执行命中动作。
pub(crate) fn pointer_up(x: f32, y: f32) {
    let info = DRAG
        .lock()
        .ok()
        .and_then(|mut g| g.take().map(|p| (p.dragged, p.pressed_x, p.pressed_y)));
    if let Some((dragged, px, py)) = info {
        if !dragged {
            // 松手位置优先（手指微移几像素不影响手感），超出原命中按钮则回落到按下点
            let (tx, ty) = ((px + x) * 0.5, (py + y) * 0.5);
            click_at(px, py);
            if (tx - px).abs() + (ty - py).abs() > 400.0 {
                click_at(x, y);
            }
        }
    }
}

/// 在按下点立即触发「无拖拽歧义」的点击（页签/胶囊/节点等单击），返回是否已消费。
/// 为兼容触屏（部分设备拖动中断不发 released），单击动作在按下时立即执行。
pub(crate) fn pointer_click_immediate(x: f32, y: f32) {
    if let Ok(mut g) = DRAG.lock() {
        if let Some(p) = g.as_mut() {
            p.dragged = true; // 已立即执行过，松手不再重复触发
        }
    }
    click_at(x, y);
}

fn click_at(x: f32, y: f32) {
    let act = crate::ui().lock().ok().and_then(|u| {
        u.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a)
    });
    if let Some(a) = act {
        apply_act(a);
    }
}

fn current_scroll() -> f32 {
    crate::ui().lock().ok().map(|u| u.scroll).unwrap_or(0.0)
}

fn clamp_scroll(new_val: f32) {
    if let Ok(mut u) = crate::ui().lock() {
        u.scroll = new_val.max(0.0);
    }
}

pub(crate) fn scroll_by(delta: f32) {
    let cur = current_scroll();
    clamp_scroll(cur + delta);
}

pub(crate) fn cycle_tab() {
    if let Ok(mut u) = crate::ui().lock() {
        let cur = TABS.iter().position(|t| *t == u.tab).unwrap_or(0);
        u.tab = TABS[(cur + 1) % TABS.len()];
        u.scroll = 0.0;
    }
}

pub(crate) fn step_selection(delta: i32) {
    if let Ok(mut u) = crate::ui().lock() {
        match u.tab {
            Tab::Chart => {
                let len = chart::chapter_quests(u.chapter).len().max(1) as i32;
                u.selected = ((u.selected as i32 + delta).rem_euclid(len)) as usize;
            }
            Tab::Boon => u.boon_sel = ((u.boon_sel as i32 + delta).rem_euclid(7)) as usize,
            Tab::Compendium => {
                u.comp_kind = ((u.comp_kind as i32 + delta).rem_euclid(4)) as usize;
                u.scroll = 0.0;
            }
            _ => {}
        }
    }
}

fn notify(msg: impl Into<String>) {
    let until = crate::now_frame_value().saturating_add(160);
    if let Ok(mut u) = crate::ui().lock() {
        u.notice = Some((msg.into(), until));
    }
}

fn apply_act(act: Act) {
    match act {
        Act::Tab(t) => {
            if let Ok(mut u) = crate::ui().lock() {
                u.tab = t;
                u.scroll = 0.0;
            }
        }
        Act::Chip(i) => {
            if let Ok(mut u) = crate::ui().lock() {
                u.chapter = i.min(pack_gen::CHAPTERS.len().saturating_sub(1));
                u.selected = 0;
                u.scroll = 0.0;
            }
        }
        Act::Node(i) => {
            if let Ok(mut u) = crate::ui().lock() {
                u.selected = i;
                u.scroll = 0.0;
            }
        }
        Act::Track => {
            let qi = crate::ui().lock().ok().and_then(|u| {
                let qs = chart::chapter_quests(u.chapter);
                let sel = u.selected.min(qs.len().saturating_sub(1));
                qs.get(sel).copied()
            });
            if let Some(qi) = qi {
                Starguide::queue_cmd(format!("/starguide track {}", pack_gen::QUESTS[qi as usize].id));
                let title = pack_gen::QUESTS[qi as usize].id.to_string();
                notify(format!("已设为追踪：{title}（若未解锁请留意聊天提示）"));
            }
        }
        Act::Untrack => {
            Starguide::queue_cmd("/starguide untrack");
            notify("已取消手动追踪（自动追踪当前主线）");
        }
        Act::Hint => {
            notify("已请求「做法」提示，请看屏幕提示 / 聊天栏");
            let qi = crate::ui().lock().ok().and_then(|u| {
                let qs = chart::chapter_quests(u.chapter);
                qs.get(u.selected.min(qs.len().saturating_sub(1))).copied()
            });
            match qi {
                Some(qi) => Starguide::queue_cmd(format!("/starguide hint {}", pack_gen::QUESTS[qi as usize].id)),
                None => Starguide::queue_cmd("/starguide hint"),
            }
        }
        Act::Skip => {
            let qi = crate::ui().lock().ok().and_then(|u| chart::chapter_quests(u.chapter).get(u.selected).copied());
            if let Some(qi) = qi {
                Starguide::queue_cmd(format!("/starguide skip {}", pack_gen::QUESTS[qi as usize].id));
                notify("已请求跳过当前支线");
            }
        }
        Act::Close => crate::close_flag().store(true, Ordering::Relaxed),
        Act::DismissNotice => {
            if let Ok(mut u) = crate::ui().lock() {
                u.notice = None;
            }
        }
        Act::BountyTake(bi) => {
            if bi == u16::MAX {
                Starguide::queue_cmd("/starguide bounty take");
                notify("已请求随机接取一条委托");
            } else {
                Starguide::queue_cmd(format!("/starguide bounty pick {bi}"));
                notify("已请求接取该委托，请留意委托进度");
            }
        }
        Act::BountyDrop(slot) => {
            Starguide::queue_cmd(format!("/starguide bounty drop {}", slot + 1));
            notify(format!("已放弃第 {} 槽委托", slot + 1));
        }
        Act::ShopBuy(idx) => {
            if let Some(s) = shop::CATALOG.get(idx) {
                Starguide::queue_cmd(format!("/starguide shop {}", s.id));
                notify(format!("兑换请求已发送（{} 星屑）", s.cost));
            }
        }
        Act::BoonSelect(i) => {
            if let Ok(mut u) = crate::ui().lock() {
                u.boon_sel = i.min(6);
            }
        }
        Act::CompKind(i) => {
            if let Ok(mut u) = crate::ui().lock() {
                u.comp_kind = i.min(3);
                u.scroll = 0.0;
            }
        }
        Act::Recall => {
            Starguide::queue_cmd("/starguide recall");
            notify("正在发动「星引归途」…");
        }
        Act::Mark(slot) => {
            Starguide::queue_cmd(format!("/starguide mark {}", slot + 1));
            notify(format!("正在记录星标 {} 的当前位置…", slot + 1));
        }
        Act::Warp(slot) => {
            Starguide::queue_cmd(format!("/starguide warp {}", slot + 1));
            notify(format!("正在传送至星标 {}…", slot + 1));
        }
    }
}

// ---------------------------------------------------------------------------
// 绘制原语
// ---------------------------------------------------------------------------

fn tr(host: &dyn ClientHost, key: &str) -> String {
    host.text_string(&Text::translate(key, vec![]))
}

fn tr_args(host: &dyn ClientHost, key: &str, args: Vec<Text>) -> String {
    host.text_string(&Text::translate(key, args))
}

fn item_key_of(host: &dyn ClientHost, id: &str) -> Option<ItemKey> {
    let ident = Identifier::parse(id).ok()?;
    host.item_key(&ident)
}

fn fill_r(draw: &mut dyn DrawContext, r: ui_theme::Rect, color: u32) {
    if r.w > 0.0 && r.h > 0.0 {
        draw.fill([r.x, r.y, r.w, r.h], color);
    }
}

fn panel(draw: &mut dyn DrawContext, r: ui_theme::Rect, accent_rgb: u32, emphasis: bool) {
    draw.fill_gradient([r.x, r.y, r.w, r.h], rgba(0x16203A, 0.95), rgba(0x0B1122, 0.96));
    let border = if emphasis { rgba(accent_rgb, 0.85) } else { rgba(0x3A4A78, 0.55) };
    draw.fill([r.x, r.y, r.w, 1.0], border);
    draw.fill([r.x, r.bottom() - 1.0, r.w, 1.0], rgba(0x050812, 0.9));
    draw.fill([r.x, r.y, 1.0, r.h], border);
    draw.fill([r.right() - 1.0, r.y, 1.0, r.h], rgba(0x050812, 0.9));
    draw.fill([r.x + 1.0, r.y + 1.0, (r.w - 2.0).max(0.0), 1.0], rgba(accent_rgb, 0.18));
    draw.fill([r.x, r.y, 12.0, 2.0], rgba(accent_rgb, 0.9));
    draw.fill([r.x, r.y, 2.0, 8.0], rgba(accent_rgb, 0.9));
}

fn draw_button(draw: &mut dyn DrawContext, r: ui_theme::Rect, label: &str, hover: bool, mode: u8) {
    let (bg, border, fg) = button_colors(hover, mode);
    fill_r(draw, r, bg);
    draw.fill([r.x, r.y, r.w, 1.0], border);
    draw.fill([r.x, r.bottom() - 1.0, r.w, 1.0], border);
    draw.fill([r.x, r.y, 1.0, r.h], border);
    draw.fill([r.right() - 1.0, r.y, 1.0, r.h], border);
    draw.quad([[r.x, r.y], [r.x + 5.0, r.y], [r.x, r.y + 5.0], [r.x, r.y + 5.0]], rgba(0xFFFFFF, if mode == 2 { 0.04 } else { 0.2 }));

    let tw = draw.text_width(label);
    if tw > r.w - 6.0 && tw > 1.0 {
        let scale = ((r.w - 6.0) / tw).clamp(0.62, 1.0);
        draw.text_scaled(label, [r.x + 3.0, r.y + (r.h - 9.0 * scale) * 0.5], scale, fg, mode != 2);
    } else {
        draw.text(label, [r.x + (r.w - tw).max(0.0) * 0.5, r.y + (r.h - 9.0) * 0.5], fg, mode != 2);
    }
}

fn badge(draw: &mut dyn DrawContext, r: ui_theme::Rect, label: &str, color_rgb: u32, filled: bool) {
    let bg = if filled { rgba(color_rgb, 0.24) } else { rgba(0x121A30, 0.85) };
    fill_r(draw, r, bg);
    let b = rgba(color_rgb, if filled { 0.9 } else { 0.45 });
    draw.fill([r.x, r.y, r.w, 1.0], b);
    draw.fill([r.x, r.bottom() - 1.0, r.w, 1.0], b);
    draw.fill([r.x, r.y, 1.0, r.h], b);
    draw.fill([r.right() - 1.0, r.y, 1.0, r.h], b);
    let tw = draw.text_width(label);
    let fg = if filled { 0xFFFFFFFF } else { rgba(color_rgb, 0.95) };
    draw.text(label, [r.x + (r.w - tw).max(0.0) * 0.5, r.y + (r.h - 9.0) * 0.5], fg, false);
}

fn bar(draw: &mut dyn DrawContext, x: f32, y: f32, w: f32, h: f32, frac: f32, color_rgb: u32) {
    if w <= 1.0 {
        return;
    }
    draw.fill([x, y, w, h], 0x800A1020);
    let f = frac.clamp(0.0, 1.0);
    let fw = (w * f).round();
    if fw > 0.0 {
        draw.fill([x, y, fw, (h - 1.0).max(1.0)], rgba(color_rgb, 0.88));
        draw.fill([x, y, fw, 1.0], rgba(0xFFFFFF, 0.35));
    }
}

fn wrap_cn(draw: &dyn DrawContext, s: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch == '\n' {
            lines.push(std::mem::take(&mut cur));
            continue;
        }
        let mut next = cur.clone();
        next.push(ch);
        if draw.text_width(&next) > max_w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn fit_text(draw: &dyn DrawContext, s: &str, max_w: f32) -> String {
    if max_w <= 4.0 {
        return String::new();
    }
    if draw.text_width(s) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let mut test = out.clone();
        test.push(ch);
        test.push('…');
        if draw.text_width(&test) > max_w {
            out.push('…');
            return out;
        }
        out.push(ch);
    }
    out
}

fn text_fit(draw: &mut dyn DrawContext, s: &str, x: f32, y: f32, max_w: f32, color: u32, shadow: bool) {
    let t = fit_text(draw, s, max_w);
    if !t.is_empty() {
        draw.text(&t, [x, y], color, shadow);
    }
}

fn draw_item_icon(host: &dyn ClientHost, draw: &mut dyn DrawContext, id: &str, x: f32, y: f32, size: f32, frame: bool) {
    if frame {
        draw.fill([x - 2.0, y - 2.0, size + 4.0, size + 4.0], 0xD80B1120);
        draw.fill([x - 2.0, y - 2.0, size + 4.0, 1.0], rgba(0x4A5E90, 0.7));
        draw.fill([x - 2.0, y + size + 1.0, size + 4.0, 1.0], rgba(0x1E2842, 0.9));
    }
    if let Some(k) = item_key_of(host, id) {
        let _ = draw.item(k, [x, y], size);
    }
}

fn star4(draw: &mut dyn DrawContext, cx: f32, cy: f32, r: f32, color: u32) {
    let (v, h) = star_spikes(cx, cy, r, 0.24);
    draw.quad(v, color);
    draw.quad(h, color);
}

fn circle_fill(draw: &mut dyn DrawContext, cx: f32, cy: f32, r: f32, color: u32) {
    let ir = r.round().max(1.0) as i32;
    for dy in -ir..=ir {
        let fy = dy as f32;
        let inside = (r * r - fy * fy).max(0.0).sqrt();
        draw.fill([cx - inside, cy + fy, inside * 2.0 + 1.0, 1.0], color);
    }
}

fn circle_ring(draw: &mut dyn DrawContext, cx: f32, cy: f32, r: f32, thick: f32, color: u32) {
    let step = 1.5f32;
    let span = (r + thick + 1.0) * 2.0;
    let n = (span / step).ceil() as i32;
    let r_in = (r - thick * 0.5).max(0.0);
    let r_out = r + thick * 0.5 + 0.5;
    for i in 0..=n {
        for j in 0..=n {
            let px = cx - span * 0.5 + i as f32 * step;
            let py = cy - span * 0.5 + j as f32 * step;
            let d = ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt();
            if d >= r_in && d <= r_out {
                draw.fill([px, py, step + 0.2, step + 0.2], color);
            }
        }
    }
}

fn reticle(draw: &mut dyn DrawContext, r: ui_theme::Rect, color: u32, len: f32) {
    let l = len.min(r.w * 0.35).min(r.h * 0.35).max(3.0);
    draw.fill([r.x, r.y, l, 2.0], color);
    draw.fill([r.x, r.y, 2.0, l], color);
    draw.fill([r.right() - l, r.y, l, 2.0], color);
    draw.fill([r.right() - 2.0, r.y, 2.0, l], color);
    draw.fill([r.x, r.bottom() - 2.0, l, 2.0], color);
    draw.fill([r.x, r.bottom() - l, 2.0, l], color);
    draw.fill([r.right() - l, r.bottom() - 2.0, l, 2.0], color);
    draw.fill([r.right() - 2.0, r.bottom() - l, 2.0, l], color);
}

fn push_hit(hits: &mut Vec<(ui_theme::Rect, Act)>, r: ui_theme::Rect, clip: ui_theme::Rect, act: Act) {
    if r.x >= clip.x - 0.5
        && r.y >= clip.y - 0.5
        && r.right() <= clip.right() + 0.5
        && r.bottom() <= clip.bottom() + 0.5
    {
        hits.push((r, act));
    }
}

fn hover_in(mouse: [f32; 2], r: ui_theme::Rect, clip: ui_theme::Rect) -> bool {
    clip.contains(mouse[0], mouse[1]) && r.contains(mouse[0], mouse[1])
}

fn draw_space_bg(draw: &mut dyn DrawContext, w: f32, h: f32, accent_rgb: u32, frame: u32) {
    draw.fill_gradient([0.0, 0.0, w, h], 0xFF0A1228, 0xFF060913);
    draw.fill_gradient([0.0, 0.0, w, h * 0.38], rgba(accent_rgb, 0.09), rgba(accent_rgb, 0.0));
    for (x, y, b, tier) in starfield(0x57A2_1DE5, 125) {
        let sx = x * w;
        let sy = y * h;
        let twinkle = ((frame.wrapping_mul(3) + tier as u32 * 37) % 90) as f32 / 90.0;
        let alpha = (b * 0.72 + twinkle * 0.28).clamp(0.15, 0.95);
        let c = rgba(0xDCEBFF, alpha);
        if tier == 0 {
            star4(draw, sx, sy, 3.0, rgba(accent_rgb, alpha * 0.8));
        } else if tier == 1 {
            draw.fill([sx - 0.5, sy - 0.5, 2.0, 2.0], c);
        } else {
            draw.fill([sx, sy, 1.2, 1.2], c);
        }
    }
}

fn state_color_of(rs: chart::RowState) -> u32 {
    match rs {
        chart::RowState::Done => 0xFFD966,
        chart::RowState::Active => 0x7FD4FF,
        chart::RowState::Locked => 0x5A6478,
    }
}

fn boon_name_key(boon_id: &str) -> String {
    format!("starguide.boon.{boon_id}")
}

fn comp_label(_host: &dyn ClientHost, id: &str) -> String {
    if let Some(zh) = compendium_gen::label_zh(id) {
        return zh.to_string();
    }
    id.rsplit(':').next().unwrap_or(id).replace('_', " ")
}

fn short_dim(dim: &str) -> &str {
    match dim {
        "minecraft:overworld" => "主世界",
        "minecraft:the_nether" => "下界",
        "minecraft:the_end" => "末地",
        s => s.rsplit(':').next().unwrap_or(s),
    }
}


/// 大字模式包装器：逻辑画布缩小 1/S，所有绘制坐标与字号放大 S。
/// 这样文字、图标、星芒、连线整体等比放大，而 `fit_text` / `wrap_cn` 仍按原字号测宽（比例不变），排版不会散。
struct ScaleDraw<'a> {
    inner: &'a mut dyn DrawContext,
    s: f32,
}

impl<'a> DrawContext for ScaleDraw<'a> {
    fn size(&self) -> [f32; 2] {
        let [w, h] = self.inner.size();
        [w / self.s, h / self.s]
    }

    fn text_width(&self, text: &str) -> f32 {
        self.inner.text_width(text)
    }

    fn text(&mut self, text: &str, at: [f32; 2], argb: u32, shadow: bool) {
        let s = self.s;
        self.inner.text_scaled(text, [at[0] * s, at[1] * s], s, argb, shadow);
    }

    fn text_scaled(&mut self, text: &str, at: [f32; 2], scale: f32, argb: u32, shadow: bool) {
        self.inner.text_scaled(text, [at[0] * self.s, at[1] * self.s], scale * self.s, argb, shadow);
    }

    fn fill(&mut self, rect: [f32; 4], argb: u32) {
        let s = self.s;
        self.inner.fill([rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s], argb);
    }

    fn fill_gradient(&mut self, rect: [f32; 4], top: u32, bottom: u32) {
        let s = self.s;
        self.inner.fill_gradient([rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s], top, bottom);
    }

    fn quad(&mut self, points: [[f32; 2]; 4], argb: u32) {
        let s = self.s;
        self.inner.quad(points.map(|p| [p[0] * s, p[1] * s]), argb);
    }

    fn item(&mut self, item: ItemKey, at: [f32; 2], size: f32) -> bool {
        self.inner.item(item, [at[0] * self.s, at[1] * self.s], size * self.s)
    }

    fn with_scissor(
        &mut self,
        rect: [f32; 4],
        draw: &mut dyn FnMut(&mut dyn DrawContext),
    ) -> Result<(), GuiClipRefusal> {
        let s = self.s;
        self.inner.with_scissor([rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s], &mut |d| {
            let mut sub = ScaleDraw { inner: d, s };
            draw(&mut sub);
        })
    }

    fn gui_tooltip(&mut self, lines: &[Text], at: [f32; 2]) -> Result<(), TextFormError> {
        self.inner.gui_tooltip(lines, [at[0] * self.s, at[1] * self.s])
    }
}

// ---------------------------------------------------------------------------
// 主入口：绘制整个星图屏
// ---------------------------------------------------------------------------

pub(crate) fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
    let big = crate::big_text_on(host);
    let scale = if big { 1.14f32 } else { 1.0f32 };
    // 大字模式下鼠标坐标映射回逻辑画布
    let m = if big { [mouse[0] / scale, mouse[1] / scale] } else { mouse };
    if big {
        let mut sd = ScaleDraw { inner: draw, s: scale };
        draw_inner(host, &mut sd, m);
    } else {
        draw_inner(host, draw, mouse);
    }
}

fn draw_inner(host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
    let [w, h] = draw.size();
    let frame = crate::next_frame();

    let (tab, chapter, selected, boon_sel, comp_kind, mut scroll, st) = match crate::ui().lock() {
        Ok(u) => (u.tab, u.chapter.min(pack_gen::CHAPTERS.len().saturating_sub(1)), u.selected, u.boon_sel, u.comp_kind, u.scroll, u.state.clone()),
        Err(_) => return,
    };
    let chapter = chapter.min(pack_gen::CHAPTERS.len().saturating_sub(1));
    let accent = chapter_rgb(chapter);
    let mut selected_out = selected;

    draw_space_bg(draw, w, h, accent, frame);

    let s = ui_theme::screen([w, h]);
    let mut hits: Vec<(ui_theme::Rect, Act)> = Vec::new();

    draw_header(host, draw, &s.header, st.as_ref(), accent);
    draw_tabs(draw, &s.tabs, tab, accent, mouse, &mut hits);

    let new_scroll = match tab {
        Tab::Chart => {
            let mut uv = ChartUiView { chapter, selected, scroll };
            let ns = draw_chart_tab(host, draw, &mut uv, &s, st.as_ref(), mouse, &mut hits);
            selected_out = uv.selected;
            ns
        }
        Tab::Bounty => draw_bounty_tab(host, draw, s.body, st.as_ref(), scroll, mouse, &mut hits),
        Tab::Boon => draw_boon_tab(host, draw, s.body, st.as_ref(), boon_sel, scroll, mouse, &mut hits),
        Tab::Shop => draw_shop_tab(host, draw, s.body, st.as_ref(), scroll, mouse, &mut hits),
        Tab::Compendium => draw_comp_tab(host, draw, s.body, st.as_ref(), comp_kind, scroll, mouse, &mut hits),
    };
    scroll = new_scroll;

    // 顶部中央操作回执横幅（2.5 秒后自动消失）
    if let Some(notice_opt) = crate::ui().lock().ok().and_then(|u| u.notice.clone()) {
        if frame <= notice_opt.1 {
            let msg = fit_text(draw, &notice_opt.0, w - 60.0);
            let bw = (draw.text_width(&msg) + 26.0).min(w - 24.0);
            let bx = (w - bw) * 0.5;
            let by = s.header.bottom() + 3.0;
            draw.fill([bx, by, bw, 20.0], 0xE814_1E36);
            draw.fill([bx, by, 2.5, 20.0], 0xFF7F_D4FF);
            draw.fill([bx, by, bw, 1.0], 0x667F_D4FF);
            text_fit(draw, &msg, bx + 7.0, by + 5.5, bw - 12.0, 0xFFE8_F4FF, false);
            // 点击横幅可手动关闭
            hits.push((ui_theme::Rect::new(bx, by, bw, 20.0), Act::DismissNotice));
        } else if let Ok(mut u) = crate::ui().lock() {
            u.notice = None;
        }
    }

    let hint = tr(host, "starguide.ui.keys_hint");
    text_fit(draw, &hint, s.hint_key.x + 2.0, s.hint_key.y + 7.0, s.hint_key.w - 4.0, 0xFF8FA3C8, false);
    draw_button(draw, s.close, &tr(host, "starguide.ui.close"), s.close.contains(mouse[0], mouse[1]), 0);
    hits.push((s.close, Act::Close));

    // 一次性回写滚动夹紧值与命中表
    if let Ok(mut u) = crate::ui().lock() {
        u.scroll = scroll;
        u.chapter = chapter;
        u.selected = selected_out.min(chart::chapter_quests(chapter).len().saturating_sub(1));
        u.hits = hits;
    }
}

struct ChartUiView {
    chapter: usize,
    selected: usize,
    scroll: f32,
}

fn draw_header(host: &dyn ClientHost, draw: &mut dyn DrawContext, r: &ui_theme::Rect, st: Option<&PlayerState>, accent_rgb: u32) {
    draw.fill_gradient([r.x, r.y, r.w, r.h], rgba(0x19254A, 0.92), rgba(0x0E152B, 0.88));
    draw.fill([r.x, r.bottom() - 1.5, r.w, 1.5], rgba(accent_rgb, 0.65));

    let (ic_x, ic_y) = (r.x + 18.0, r.y + r.h * 0.5);
    star4(draw, ic_x, ic_y, 11.0, rgba(0xFFD966, 0.25));
    star4(draw, ic_x, ic_y, 7.5, 0xFFFFD966);

    let title = "星引 · 星图";
    draw.text_scaled(title, [r.x + 34.0, r.y + 7.0], 1.35, 0xFFFFE9B0, true);

    let (qd, tot, lit, dust, days) = match st {
        Some(s) => (s.quests_done, pack_gen::QUESTS.len() as u32, s.chapters.count_ones(), s.dust, s.days),
        None => (0, pack_gen::QUESTS.len() as u32, 0, 0, 0),
    };
    let labels = [
        tr(host, "starguide.ui.stat_quest"),
        tr(host, "starguide.ui.stat_lit"),
        tr(host, "starguide.ui.dust"),
        tr(host, "starguide.ui.stat_day"),
    ];
    let vals = [format!("{qd}/{tot}"), format!("{lit}/7"), format!("{dust}"), format!("{days}")];
    let cols = [0x7FD4FFu32, 0xFFD966, 0xC9A7FF, 0x6EE7A8];
    let pws: Vec<f32> = (0..4).map(|i| draw.text_width(&labels[i]) + draw.text_width(&vals[i]) + 22.0).collect();
    let total_w: f32 = pws.iter().sum::<f32>() + 15.0;

    if total_w < r.w - 150.0 {
        let mut x = r.right() - 6.0 - total_w + 5.0;
        for i in 0..4 {
            let pr = ui_theme::Rect::new(x, r.y + 11.0, pws[i], 23.0);
            fill_r(draw, pr, rgba(0x0B1326, 0.85));
            draw.fill([pr.x, pr.y, 2.0, pr.h], rgba(cols[i], 0.95));
            draw.text(&labels[i], [pr.x + 6.0, pr.y + 7.0], 0xFFA9B8D8, false);
            draw.text(&vals[i], [pr.x + 11.0 + draw.text_width(&labels[i]), pr.y + 7.0], rgba(cols[i], 1.0), false);
            x += pws[i] + 5.0;
        }
    } else {
        let line = format!(
            "{} {}  {} {}  {} {}  {} {}",
            labels[0], vals[0], labels[1], vals[1], labels[2], vals[2], labels[3], vals[3]
        );
        text_fit(draw, &line, r.x + 34.0, r.y + 29.0, r.w - 40.0, 0xFFB9C8E8, false);
    }
}

fn draw_tabs(
    draw: &mut dyn DrawContext,
    tabs: &[ui_theme::Rect],
    cur: Tab,
    accent_rgb: u32,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) {
    for (i, r) in tabs.iter().enumerate() {
        let t = TABS[i];
        let active = t == cur;
        let hov = r.contains(mouse[0], mouse[1]);
        let bg = if active { rgba(accent_rgb, 0.22) } else if hov { rgba(0x2B3A66, 0.75) } else { rgba(0x10182C, 0.85) };
        fill_r(draw, *r, bg);
        let border = if active { rgba(accent_rgb, 0.95) } else { rgba(0x3A4A78, 0.45) };
        draw.fill([r.x, r.y, r.w, 1.0], if active { border } else { rgba(0x3A4A78, 0.3) });
        draw.fill([r.x, r.bottom() - 1.0, r.w, 1.0], border);
        if active {
            draw.fill([r.x + 4.0, r.bottom() - 2.5, (r.w - 8.0).max(0.0), 2.5], rgba(accent_rgb, 1.0));
        }
        let label = match t {
            Tab::Chart => "星图",
            Tab::Bounty => "委托",
            Tab::Boon => "星辉",
            Tab::Shop => "兑换",
            Tab::Compendium => "图鉴",
        };
        let fg = if active { 0xFFFFFFFF } else if hov { 0xFFE0EAFF } else { 0xFFA9B8D8 };
        let tw = draw.text_width(label);
        if tw <= r.w - 6.0 {
            draw.text(label, [r.x + (r.w - tw).max(0.0) * 0.5, r.y + (r.h - 9.0) * 0.5], fg, active);
        } else {
            draw.text_scaled(label, [r.x + 3.0, r.y + 7.5], 0.82, fg, false);
        }
        hits.push((*r, Act::Tab(t)));
    }
}

// ---------------------------------------------------------------------------
// 分页 1：星图
// ---------------------------------------------------------------------------

fn draw_chart_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    uv: &mut ChartUiView,
    s: &ui_theme::ScreenLayout,
    st: Option<&PlayerState>,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let chips = chapter_chips(s.body);
    for (i, r) in chips.iter().enumerate() {
        let ch = &pack_gen::CHAPTERS[i];
        let active = i == uv.chapter;
        let hov = r.contains(mouse[0], mouse[1]);
        let lit = st.map(|s| s.chapter_lit(i)).unwrap_or(false);
        let open = st.map(|s| chart::chapter_open(s, i)).unwrap_or(i == 0);
        let cr = chapter_rgb(i);
        let bg = if active { rgba(cr, 0.22) } else if hov { rgba(0x263458, 0.8) } else { rgba(0x10182C, 0.82) };
        fill_r(draw, *r, bg);
        let bc = if active { rgba(cr, 0.95) } else if lit { rgba(0xFFD966, 0.55) } else { rgba(0x3A4A78, 0.5) };
        draw.fill([r.x, r.y, r.w, 1.0], bc);
        draw.fill([r.x, r.bottom() - if active { 2.0 } else { 1.0 }, r.w, if active { 2.0 } else { 1.0 }], bc);

        let name = tr(host, &format!("starguide.chapter.{}", ch.id));
        let tw = draw.text_width(&name);
        let fg = if active { 0xFFFFFFFF } else if lit { 0xFFFFD966 } else if open { 0xFFCBD8F0 } else { 0xFF8A96B2 };
        if tw + 8.0 <= r.w {
            draw.text(&name, [r.x + (r.w - tw) * 0.5, r.y + 7.0], fg, active);
        } else {
            draw.text_scaled(&name, [r.x + 3.0, r.y + 7.5], 0.8, fg, false);
        }
        hits.push((*r, Act::Chip(i)));
    }

    let (canvas, detail) = chart_panels(s.body);
    let ch = &pack_gen::CHAPTERS[uv.chapter];
    let accent_rgb = chapter_rgb(uv.chapter);
    let chapter_idx = uv.chapter;

    panel(draw, canvas, accent_rgb, false);
    let _ = draw.with_scissor(
        [canvas.x + 1.0, canvas.y + 1.0, (canvas.w - 2.0).max(1.0), (canvas.h - 2.0).max(1.0)],
        &mut |d| {
            d.fill_gradient([canvas.x, canvas.y, canvas.w, canvas.h], rgba(0x111C38, 0.95), rgba(0x070C1A, 0.98));
            d.fill_gradient(
                [canvas.x, canvas.bottom() - canvas.h * 0.5, canvas.w, canvas.h * 0.5],
                rgba(accent_rgb, 0.0),
                rgba(accent_rgb, 0.09),
            );
            for (x, y, b, tier) in starfield(9000 + chapter_idx as u64, 64) {
                let sx = canvas.x + x * canvas.w;
                let sy = canvas.y + 20.0 + y * (canvas.h - 24.0).max(10.0);
                let a = (b * 0.8).clamp(0.2, 0.85);
                if tier == 0 {
                    star4(d, sx, sy, 2.2, rgba(0xFFFFFF, a));
                } else {
                    d.fill([sx, sy, 1.2, 1.2], rgba(0xBBD2FF, a));
                }
            }
        },
    );

    let quests = chart::chapter_quests(chapter_idx);
    let done_q = quests.iter().filter(|qi| st.map(|s| s.is_done(**qi as usize)).unwrap_or(false)).count();
    let total_q = quests.len().max(1);
    let blurb = tr(host, &format!("starguide.chapter.{}.blurb", ch.id));
    draw.fill_gradient([canvas.x + 2.0, canvas.y + 2.0, (canvas.w - 4.0).max(1.0), 20.0], rgba(0x0A1224, 0.88), rgba(0x0A1224, 0.4));
    text_fit(draw, &blurb, canvas.x + 8.0, canvas.y + 7.0, canvas.w - 86.0, 0xFFC7D6F5, false);
    let lit = st.map(|s| s.chapter_lit(chapter_idx)).unwrap_or(false);
    let cnt_label = if lit { "已点亮" } else { "进度" };
    let cnt_full = format!("{cnt_label} {done_q}/{total_q}");
    let cw = draw.text_width(&cnt_full) + 12.0;
    badge(
        draw,
        ui_theme::Rect::new(canvas.right() - cw - 5.0, canvas.y + 4.0, cw, 14.0),
        &cnt_full,
        if lit { 0xFFD966 } else { accent_rgb },
        true,
    );

    let pos = map_nodes(canvas, ch.nodes);
    let frame_now = crate::now_frame_value();
    for e in ch.edges {
        let (Some(&a), Some(&b)) = (pos.get(e[0] as usize), pos.get(e[1] as usize)) else { continue };
        let a_done = quests.get(e[0] as usize).map(|qi| st.map(|s| s.is_done(*qi as usize)).unwrap_or(false)).unwrap_or(false);
        let b_done = quests.get(e[1] as usize).map(|qi| st.map(|s| s.is_done(*qi as usize)).unwrap_or(false)).unwrap_or(false);
        let (core_alpha, glow_alpha, hw) = if a_done && b_done {
            (0.95, 0.14, 1.3)
        } else if a_done || b_done {
            (0.62, 0.10, 1.1)
        } else {
            (0.24, 0.04, 0.8)
        };
        let cr = if a_done && b_done { 0xFFD966 } else { accent_rgb };
        if let Some(glow) = thick_segment(a, b, hw * 3.0) {
            draw.quad(glow, rgba(cr, glow_alpha));
        }
        if let Some(seg) = thick_segment(a, b, hw) {
            draw.quad(seg, rgba(cr, core_alpha));
        }
        if a_done || b_done {
            let t = ((frame_now.wrapping_add(e[0] as u32 * 23)) % 70) as f32 / 70.0;
            star4(draw, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, 2.8, rgba(0xFFFFFF, 0.85));
        }
    }

    let r_node = node_radius(canvas);
    for (i, &(nx, ny)) in pos.iter().enumerate() {
        let Some(&qi) = quests.get(i) else { continue };
        let q = &pack_gen::QUESTS[qi as usize];
        let rs = st.map(|s| chart::row_state(s, qi)).unwrap_or(chart::RowState::Locked);
        let is_sel = i == uv.selected;
        let tracked = st.map(|s| s.track == qi as i32).unwrap_or(false);
        let state_rgb = state_color_of(rs);
        let glow_rgb = if rs == chart::RowState::Done { 0xFFD966 } else { accent_rgb };

        if rs != chart::RowState::Locked || is_sel {
            circle_fill(draw, nx, ny, r_node + 6.0, rgba(glow_rgb, 0.07));
            circle_fill(draw, nx, ny, r_node + 3.5, rgba(glow_rgb, 0.11));
        }
        circle_fill(draw, nx, ny, r_node + 1.0, rgba(0x0A1226, 0.96));
        circle_ring(draw, nx, ny, r_node, 1.1, rgba(state_rgb, if rs == chart::RowState::Locked { 0.5 } else { 0.95 }));

        if q.chapter_star {
            circle_ring(draw, nx, ny, r_node * 0.70, 0.9, rgba(glow_rgb, 0.55));
            let star_r = if rs == chart::RowState::Done { r_node * 0.90 } else { r_node * 0.72 };
            star4(draw, nx, ny, star_r, rgba(state_rgb, if rs == chart::RowState::Locked { 0.55 } else { 1.0 }));
        } else {
            let sp = match rs {
                chart::RowState::Done => r_node * 0.82,
                chart::RowState::Active => r_node * 0.78,
                chart::RowState::Locked => r_node * 0.52,
            };
            star4(draw, nx, ny, sp, rgba(state_rgb, if rs == chart::RowState::Locked { 0.6 } else { 1.0 }));
            draw.fill([nx - 1.5, ny - 1.5, 3.0, 3.0], 0xFFFFFFFF);
        }

        if tracked {
            draw.quad(diamond_pts(nx, ny - r_node - 7.5, 2.8, 3.0), 0xFFFFD966);
        }
        if is_sel {
            reticle(draw, ui_theme::Rect::new(nx - r_node - 6.0, ny - r_node - 6.0, (r_node + 6.0) * 2.0, (r_node + 6.0) * 2.0), 0xFFFFD966, 6.0);
        }

        let label = tr(host, &format!("starguide.quest.{}.title", q.id));
        let short_label = fit_text(draw, &label, 58.0);
        let lw = draw.text_width(&short_label);
        let lx = (nx - lw * 0.5).clamp(canvas.x + 3.0, (canvas.right() - lw - 3.0).max(canvas.x + 3.0));
        let ly = (ny + r_node + 5.0).min(canvas.bottom() - 13.0);
        let fg = match rs {
            chart::RowState::Done => 0xFFFFE199,
            chart::RowState::Active => 0xFFF0F6FF,
            chart::RowState::Locked => 0xFF8C99B8,
        };
        draw.text(&short_label, [lx, ly], fg, true);

        let hit_r = ui_theme::Rect::new(nx - r_node - 6.0, ny - r_node - 10.0, (r_node + 6.0) * 2.0, (r_node + 6.0) * 2.0 + 22.0);
        push_hit(hits, hit_r, canvas, Act::Node(i));
    }

    draw_detail_card(host, draw, uv, &quests, detail, st, mouse, hits)
}

fn detail_content_height(draw: &dyn DrawContext, host: &dyn ClientHost, q: &pack_gen::QuestDef, st: Option<&PlayerState>) -> f32 {
    let summary = tr(host, &format!("starguide.quest.{}.summary", q.id));
    let slines = wrap_cn(draw, &summary, 300.0).len().clamp(1, 3) as f32;
    let mut h = 12.0 + slines * 12.0 + 4.0 + 23.0;
    if q.steps.is_empty() {
        h += 14.0 + q.requires.len() as f32 * 13.0;
    } else {
        h += q.steps.len() as f32 * 21.0;
    }
    if st.map(|s| q.requires.iter().any(|r| engine::quest_index(r).map(|qi| !s.is_done(qi as usize)).unwrap_or(false))).unwrap_or(false) {
        h += 26.0;
    }
    h
}

fn draw_detail_card(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    uv: &mut ChartUiView,
    quests: &[u16],
    detail: ui_theme::Rect,
    st: Option<&PlayerState>,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let sel = uv.selected.min(quests.len().saturating_sub(1));
    uv.selected = sel;
    let accent_rgb = chapter_rgb(uv.chapter);
    panel(draw, detail, accent_rgb, true);

    let actions = detail_actions(detail);
    let actions_top = actions.first().map(|b| b.y).unwrap_or(detail.bottom());
    let clip_bottom = (actions_top - 5.0).max(detail.y + 40.0);

    let Some(&qi) = quests.get(sel) else {
        for (i, b) in actions.iter().enumerate() {
            let (k, act) = match i {
                0 => ("starguide.ui.close", Act::Close),
                _ => ("starguide.ui.close", Act::Close),
            };
            draw_button(draw, *b, &tr(host, k), hover_in(mouse, *b, detail), 0);
            push_hit(hits, *b, detail, act);
        }
        return uv.scroll;
    };
    let q = &pack_gen::QUESTS[qi as usize];
    let rs = st.map(|s| chart::row_state(s, qi)).unwrap_or(chart::RowState::Locked);
    let st_color = state_color_of(rs);

    let title = tr(host, &format!("starguide.quest.{}.title", q.id));
    let state_lbl = match rs {
        chart::RowState::Done => tr(host, "starguide.ui.completed"),
        chart::RowState::Active => "进行中".to_string(),
        chart::RowState::Locked => tr(host, "starguide.ui.locked"),
    };
    let sw = draw.text_width(&state_lbl) + 14.0;
    let title_s = fit_text(draw, &title, detail.w - sw - 28.0);
    draw.text_scaled(&title_s, [detail.x + 10.0, detail.y + 8.0], 1.1, rgba(st_color, 1.0), true);
    badge(draw, ui_theme::Rect::new(detail.right() - sw - 8.0, detail.y + 6.0, sw, 16.0), &state_lbl, st_color, rs != chart::RowState::Locked);

    let mut meta = tr(host, if q.tier == quest::Tier::Main { "starguide.ui.main" } else { "starguide.ui.side" });
    if st.map(|s| s.track == qi as i32).unwrap_or(false) {
        meta.push_str("  ·  追踪中");
    }
    text_fit(draw, &meta, detail.x + 10.0, detail.y + 25.0, detail.w - 20.0, 0xFF9FB4DC, false);

    let view = ui_theme::Rect::new(detail.x + 2.0, detail.y + 37.0, detail.w - 4.0, (clip_bottom - (detail.y + 37.0)).max(1.0));
    let content_h = detail_content_height(draw, host, q, st);
    let max_s = (content_h - view.h).max(0.0);
    let scroll = uv.scroll.min(max_s);
    uv.scroll = scroll;

    let q_id = q.id;
    let chapter_id = q.chapter;
    let accent_c = accent_rgb;
    let _ = draw.with_scissor([view.x, view.y, view.w, view.h], &mut |d| {
        let mut y = view.y + 1.0 - scroll;

        if rs == chart::RowState::Locked && !q.requires.is_empty() {
            if let Some(s) = st {
                let unmet: Vec<String> = q
                    .requires
                    .iter()
                    .filter(|req| engine::quest_index(req).map(|rqi| !s.is_done(rqi as usize)).unwrap_or(false))
                    .map(|rid| {
                        pack_gen::QUESTS
                            .iter()
                            .find(|qq| qq.id == *rid)
                            .map(|qq| tr(host, &format!("starguide.quest.{}.title", qq.id)))
                            .unwrap_or_else(|| rid.to_string())
                    })
                    .collect();
                if !unmet.is_empty() {
                    let line = format!("需先完成：{}", unmet.join("、"));
                    for ln in wrap_cn(d, &line, view.w - 14.0).into_iter().take(3) {
                        d.text(&ln, [view.x + 6.0, y], 0xFFFFB58A, false);
                        y += 12.0;
                    }
                }
            }
        }

        let summary = tr(host, &format!("starguide.quest.{q_id}.summary"));
        for ln in wrap_cn(d, &summary, view.w - 14.0).into_iter().take(2) {
            d.text(&ln, [view.x + 6.0, y], 0xFFD5E0F5, false);
            y += 12.0;
        }
        y += 4.0;

        draw_reward_strip(host, d, view.x + 6.0, y, view.w - 12.0, q);
        y += 27.0;

        if q.steps.is_empty() {
            d.text(&format!("点亮本章条件  ({}/{})", pack_gen::QUESTS.iter().filter(|qq| qq.chapter == chapter_id && s_is_done(st, qq.id)).count(), q.requires.len().max(1)), [view.x + 6.0, y], 0xFFFFD966, false);
            y += 14.0;
            for rid in q.requires {
                let done = engine::quest_index(rid).map(|rqi| st.map(|s| s.is_done(rqi as usize)).unwrap_or(false)).unwrap_or(false);
                let nm = pack_gen::QUESTS.iter().find(|qq| qq.id == *rid).map(|qq| tr(host, &format!("starguide.quest.{}.title", qq.id))).unwrap_or_else(|| rid.to_string());
                let mark = if done { "[√]" } else { "[ ]" };
                text_fit(d, &format!("{mark} {nm}"), view.x + 10.0, y, view.w - 20.0, if done { 0xFF6EE7A8 } else { 0xFFAAB8D8 }, false);
                y += 13.0;
            }
        } else {
            for (idx, step) in q.steps.iter().enumerate() {
                let (icon, _lbl, _verb) = describe::info(&step.objective);
                let nm = tr(host, &format!("starguide.step.{q_id}.{}", step.id));
                let need = step.objective.count();
                let (cur, done) = match st {
                    Some(s) if s.is_done(qi as usize) => (need, true),
                    Some(s) => {
                        let cur = engine::count_of(s, qi, idx as u8).min(need);
                        (cur, engine::complete(&step.objective, cur))
                    }
                    None => (0, false),
                };
                draw_item_icon(host, d, &icon, view.x + 6.0, y - 1.0, 16.0, false);
                let bx = view.x + 27.0;
                if done {
                    d.fill([bx, y + 2.0, 8.0, 8.0], rgba(0x6EE7A8, 0.9));
                    d.fill([bx + 2.0, y + 4.0, 4.0, 4.0], 0xFF0B1424);
                } else {
                    d.fill([bx, y + 2.0, 8.0, 8.0], 0xFF24314E);
                    d.fill([bx + 1.0, y + 3.0, 6.0, 6.0], 0xFF121B30);
                }
                let cnt = format!("{} ({}/{})", nm, cur, need);
                text_fit(d, &cnt, bx + 12.0, y, view.w - 48.0, if done { 0xFF7CE6A8 } else if step.optional { 0xFFB8C4DC } else { 0xFFF2F6FF }, false);
                if !done && need > 1 {
                    bar(d, bx + 12.0, y + 11.5, (view.w - 60.0).max(10.0), 3.0, cur as f32 / need as f32, accent_c);
                    y += 21.0;
                } else {
                    y += 18.0;
                }
            }
        }
        let _ = y;
    });

    let is_tracked = st.map(|s| s.track == qi as i32).unwrap_or(false);
    let can_track = rs == chart::RowState::Active;
    let skippable = st.map(|s| {
        q.tier == quest::Tier::Side && !q.chapter_star && engine::is_active(s, qi)
    }).unwrap_or(false);
    let has_recall = st.map(|s| s.has_boon(boons::STARFALL)).unwrap_or(false);

    let (k2, a2) = if skippable {
        ("starguide.ui.skip_short", Act::Skip)
    } else if has_recall {
        ("starguide.ui.recall_short", Act::Recall)
    } else {
        ("starguide.ui.close", Act::Close)
    };
    let specs: [(&str, Act, u8); 3] = if is_tracked {
        [
            ("starguide.ui.untrack_short", Act::Untrack, 0),
            ("starguide.ui.hint", Act::Hint, 0),
            (k2, a2, 0),
        ]
    } else {
        [
            ("starguide.ui.track", Act::Track, if can_track { 1 } else { 2 }),
            ("starguide.ui.hint", Act::Hint, 0),
            (k2, a2, 0),
        ]
    };
    for (b, (k, act, mode)) in actions.iter().zip(specs.iter()) {
        draw_button(draw, *b, &tr(host, k), *mode != 2 && hover_in(mouse, *b, detail), *mode);
        if *mode != 2 {
            push_hit(hits, *b, detail, *act);
        }
    }

    scroll
}

fn s_is_done(st: Option<&PlayerState>, id: &str) -> bool {
    engine::quest_index(id).map(|qi| st.map(|s| s.is_done(qi as usize)).unwrap_or(false)).unwrap_or(false)
}

fn draw_reward_strip(host: &dyn ClientHost, d: &mut dyn DrawContext, x: f32, y: f32, w: f32, q: &pack_gen::QuestDef) {
    d.fill([x, y, w, 20.0], rgba(0x1B2748, 0.65));
    d.fill([x, y, 2.0, 20.0], rgba(0xFFD966, 0.85));
    let rlabel = tr(host, "starguide.ui.reward");
    d.text(&rlabel, [x + 6.0, y + 6.0], 0xFFFFD966, false);
    let mut cx = x + 6.0 + d.text_width(&rlabel) + 8.0;

    for r in q.rewards {
        if cx > x + w - 18.0 {
            break;
        }
        match r {
            quest::Reward::Currency(n) => {
                d.fill([cx, y + 7.0, 6.0, 6.0], 0xFFC9A7FF);
                cx += 9.0;
                let s = format!("+{n}");
                d.text(&s, [cx, y + 5.0], 0xFFE6D4FF, false);
                cx += d.text_width(&s) + 10.0;
            }
            quest::Reward::Xp(n) => {
                draw_item_icon(host, d, "minecraft:experience_bottle", cx, y + 2.0, 16.0, false);
                cx += 17.0;
                let s = format!("+{n}");
                d.text(&s, [cx, y + 5.0], 0xFF8AF5B0, false);
                cx += d.text_width(&s) + 10.0;
            }
            quest::Reward::Boon(bid) => {
                if let Some(bi) = quest::boon_index(bid) {
                    draw_item_icon(host, d, boons::BOON_ICONS[bi], cx, y + 2.0, 16.0, false);
                    cx += 18.0;
                }
                let s = fit_text(d, &tr(host, &boon_name_key(bid)), (x + w - cx - 4.0).max(20.0));
                d.text(&s, [cx, y + 5.0], 0xFFFFD966, false);
                cx += d.text_width(&s) + 8.0;
            }
            quest::Reward::Item { item, count } => {
                draw_item_icon(host, d, item.raw(), cx, y + 2.0, 16.0, false);
                cx += 18.0;
                let s = format!("×{count}");
                d.text(&s, [cx, y + 5.0], 0xFFD5E0F5, false);
                cx += d.text_width(&s) + 8.0;
            }
            quest::Reward::Effect { .. } => {
                draw_item_icon(host, d, "minecraft:potion", cx, y + 2.0, 16.0, false);
                cx += 20.0;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 分页 2：委托
// ---------------------------------------------------------------------------

enum BountyLine {
    EmptyActive,
    Section,
    Active { slot: usize },
    Offer(u16),
}

fn draw_bounty_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    body: ui_theme::Rect,
    st: Option<&PlayerState>,
    scroll_in: f32,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let used = st.map(|s| s.bounties.iter().filter(|b| !b.is_empty()).count()).unwrap_or(0);
    let bar_h = 28.0;
    panel(draw, ui_theme::Rect::new(body.x, body.y, body.w, bar_h), 0xFFD966, false);
    let txt = tr_args(host, "starguide.ui.bounty_used", vec![Text::literal(used.to_string()), Text::literal(bounty::SLOTS.to_string())]);
    text_fit(draw, &txt, body.x + 10.0, body.y + 9.0, body.w - 130.0, 0xFFFFE199, false);

    let roll_r = ui_theme::Rect::new(body.right() - 112.0, body.y + 3.0, 104.0, bar_h - 6.0);
    let full = used >= bounty::SLOTS;
    draw_button(draw, roll_r, "随机接取", !full && hover_in(mouse, roll_r, body), if full { 2 } else { 1 });
    if !full {
        push_hit(hits, roll_r, body, Act::BountyTake(u16::MAX));
    }

    let view = ui_theme::Rect::new(body.x, body.y + bar_h + 6.0, body.w, (body.bottom() - body.y - bar_h - 6.0).max(20.0));
    let row_h = 62.0;
    let active_cnt = used;

    let mut drawables: Vec<(ui_theme::Rect, BountyLine)> = Vec::new();
    let mut y = view.y - scroll_in;
    if active_cnt == 0 {
        drawables.push((ui_theme::Rect::new(view.x, y, view.w, 22.0), BountyLine::EmptyActive));
        y += 28.0;
    } else if let Some(s) = st {
        for (si, slot) in s.bounties.iter().enumerate() {
            if slot.is_empty() {
                continue;
            }
            drawables.push((ui_theme::Rect::new(view.x, y, view.w, row_h), BountyLine::Active { slot: si }));
            y += row_h + 6.0;
        }
    }
    drawables.push((ui_theme::Rect::new(view.x, y, view.w, 20.0), BountyLine::Section));
    y += 24.0;
    for bi in 0..pack_gen::BOUNTIES.len() {
        drawables.push((ui_theme::Rect::new(view.x, y, view.w, row_h), BountyLine::Offer(bi as u16)));
        y += row_h + 6.0;
    }
    let total_h = y - (view.y - scroll_in);
    let max_s = (total_h - view.h).max(0.0);
    let scroll = scroll_in.clamp(0.0, max_s);
    // 如果滚动被夹紧变了，按新 scroll 修正 drawables 的 y
    let shift = scroll_in - scroll;

    for (r0, item) in drawables {
        let r = ui_theme::Rect::new(r0.x, r0.y + shift, r0.w, r0.h);
        if r.bottom() <= view.y || r.y >= view.bottom() {
            continue;
        }
        let _ = draw.with_scissor([view.x, view.y, view.w, view.h], &mut |d| match item {
            BountyLine::EmptyActive => {
                d.text("当前未接取委托。可以在下方任务板挑选，或点右上角「随机接取」。", [r.x + 4.0, r.y + 6.0], 0xFF9FB4DC, false);
            }
            BountyLine::Section => {
                let t = "委托任务板（点开直接接取）";
                d.text(t, [r.x + 2.0, r.y + 5.0], 0xFFFFD966, true);
                d.fill([r.x + 4.0 + d.text_width(t), r.y + 10.0, (view.w - d.text_width(t) - 8.0).max(0.0), 1.0], rgba(0xFFD966, 0.3));
            }
            BountyLine::Active { slot: si } => {
                if let Some(s) = st {
                    if let Some(slot) = s.bounties.get(si) {
                        if !slot.is_empty() {
                            let b = &pack_gen::BOUNTIES[slot.index as usize];
                            panel(d, r, 0xFFD966, true);
                            draw_item_icon(host, d, "minecraft:writable_book", r.x + 8.0, r.y + 8.0, 20.0, true);
                            let title = tr(host, &format!("starguide.bounty.{}.title", b.id));
                            text_fit(d, &title, r.x + 36.0, r.y + 6.0, r.w - 130.0, 0xFFFFE199, true);
                            text_fit(d, &format!("剩余 {} 分钟", slot.minutes_left()), r.x + 36.0, r.y + 18.0, r.w - 130.0, 0xFFB8C6E0, false);

                            if let Some(obj) = b.objectives.first() {
                                let (_ic, label, verb) = describe::info(&obj.objective);
                                let (cur, need) = slot.first();
                                text_fit(d, &format!("{verb} {label}  {cur}/{need}"), r.x + 36.0, r.y + 32.0, r.w - 130.0, 0xFFF0F6FF, false);
                                bar(d, r.x + 36.0, r.y + 47.0, (r.w - 140.0).max(20.0), 5.0, if need > 0 { cur as f32 / need as f32 } else { 0.0 }, 0xFFD966);
                            }
                            let dr = ui_theme::Rect::new(r.right() - 64.0, r.y + (r.h - 22.0) * 0.5, 56.0, 22.0);
                            draw_button(d, dr, "放弃", hover_in(mouse, dr, view), 0);
                            push_hit(hits, dr, view, Act::BountyDrop(si));
                        }
                    }
                }
            }
            BountyLine::Offer(bi) => {
                let b = &pack_gen::BOUNTIES[bi as usize];
                let unlocked = st.map(|s| bounty::unlocked(s, b)).unwrap_or(b.requires_chapter <= 1);
                let taken = st.map(|s| s.bounties.iter().any(|sl| !sl.is_empty() && sl.index == bi)).unwrap_or(false);
                panel(d, r, if unlocked { 0x7FD4FF } else { 0x556080 }, false);
                if let Some(obj) = b.objectives.first() {
                    let (ic, _, _) = describe::info(&obj.objective);
                    draw_item_icon(host, d, &ic, r.x + 8.0, r.y + 8.0, 20.0, true);
                }
                let title = tr(host, &format!("starguide.bounty.{}.title", b.id));
                text_fit(d, &title, r.x + 36.0, r.y + 6.0, r.w - 124.0, if unlocked { 0xFFF0F6FF } else { 0xFF8C99B8 }, false);

                if let Some(obj) = b.objectives.first() {
                    let (_ic, label, verb) = describe::info(&obj.objective);
                    let desc = if obj.count_max > obj.objective.count() {
                        format!("{verb} {label}（{}~{}）", obj.objective.count(), obj.count_max)
                    } else {
                        format!("{verb} {label} × {}", obj.objective.count())
                    };
                    text_fit(d, &desc, r.x + 36.0, r.y + 20.0, r.w - 124.0, 0xFFC7D4EE, false);
                }
                let rew = if b.xp > 0 {
                    format!("星屑 {}~{} · 经验 {}", b.dust_min, b.dust_max, b.xp)
                } else {
                    format!("星屑 {}~{}", b.dust_min, b.dust_max)
                };
                text_fit(d, &rew, r.x + 36.0, r.y + 35.0, r.w - 124.0, 0xFFC9A7FF, false);
                let foot = if !unlocked {
                    format!("需点亮 {} 个星宿后开启", b.requires_chapter)
                } else {
                    format!("时限 {} 分钟", b.minutes)
                };
                text_fit(d, &foot, r.x + 36.0, r.y + 48.0, r.w - 124.0, if unlocked { 0xFF8FA3C8 } else { 0xFFFF9E8A }, false);

                let br = ui_theme::Rect::new(r.right() - 66.0, r.y + (r.h - 24.0) * 0.5, 58.0, 24.0);
                let can_take = unlocked && !taken && used < bounty::SLOTS;
                let (lbl, mode) = if taken {
                    ("已接取", 2)
                } else if !unlocked {
                    ("未解锁", 2)
                } else {
                    ("接取", if can_take { 1 } else { 2 })
                };
                draw_button(d, br, lbl, can_take && hover_in(mouse, br, view), mode);
                if can_take {
                    push_hit(hits, br, view, Act::BountyTake(bi));
                }
            }
        });
    }
    scroll
}

// ---------------------------------------------------------------------------
// 分页 3：星辉
// ---------------------------------------------------------------------------

fn draw_boon_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    body: ui_theme::Rect,
    st: Option<&PlayerState>,
    boon_sel: usize,
    scroll_in: f32,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let owned = st.map(|s| s.boons.count_ones()).unwrap_or(0);
    text_fit(draw, &format!("已激活星辉 {owned}/7  ·  点亮每宿星核即可永久获得对应星辉"), body.x + 4.0, body.y + 4.0, body.w - 8.0, 0xFFFFD966, true);

    let view = ui_theme::Rect::new(body.x, body.y + 20.0, body.w, (body.bottom() - body.y - 20.0).max(20.0));
    let row_h = 70.0;
    let max_s = (list_height(7, row_h) - view.h).max(0.0);
    let scroll = scroll_in.clamp(0.0, max_s);

    for i in 0..7usize {
        let y = view.y - scroll + i as f32 * (row_h + 6.0);
        let r = ui_theme::Rect::new(view.x, y, view.w, row_h);
        if r.bottom() <= view.y || r.y >= view.bottom() {
            continue;
        }
        let ch = &pack_gen::CHAPTERS[i];
        let has = st.map(|s| s.has_boon(i)).unwrap_or(false);
        let accent_c = chapter_rgb(i);
        let sel = boon_sel == i;

        push_hit(hits, r, view, Act::BoonSelect(i));
        let _ = draw.with_scissor([view.x, view.y, view.w, view.h], &mut |d| {
            panel(d, r, accent_c, has || sel);
            if sel {
                reticle(d, r, rgba(accent_c, 0.9), 8.0);
            }
            let ic_bg = ui_theme::Rect::new(r.x + 8.0, r.y + 10.0, 30.0, 30.0);
            fill_r(d, ic_bg, if has { rgba(accent_c, 0.22) } else { rgba(0x121A2E, 0.9) });
            draw_item_icon(host, d, boons::BOON_ICONS[i], ic_bg.x + 6.0, ic_bg.y + 6.0, 18.0, false);
            if !has {
                d.fill([ic_bg.x, ic_bg.y, ic_bg.w, ic_bg.h], rgba(0x0A1020, 0.45));
            }

            let name = tr(host, &boon_name_key(ch.boon));
            text_fit(d, &name, r.x + 46.0, r.y + 6.0, (r.w - 142.0).max(60.0), if has { 0xFFFFE9B0 } else { 0xFFA9B4CC }, true);
            badge(
                d,
                ui_theme::Rect::new(r.x + r.w - 86.0, r.y + 5.0, 40.0, 15.0),
                if has { "已激活" } else { "未解锁" },
                if has { accent_c } else { 0x6B778F },
                has,
            );

            let desc = tr(host, &format!("{}.desc", boon_name_key(ch.boon)));
            let desc_w = if has && i != boons::WILDS && i != boons::STARFALL { (r.w - 222.0).max(90.0) } else { (r.w - 60.0).max(90.0) };
            for (li, ln) in wrap_cn(d, &desc, desc_w.max(80.0)).into_iter().take(2).enumerate() {
                d.text(&ln, [r.x + 46.0, r.y + 22.0 + li as f32 * 12.0], if has { 0xFFD5E0F5 } else { 0xFF8E9AB8 }, false);
            }

            if !has {
                d.text(
                    &tr_args(host, "starguide.ui.boon_from_ch", vec![Text::translate(&format!("starguide.chapter.{}", ch.id), vec![])]),
                    [r.x + 46.0, r.y + 51.0],
                    0xFFB0A0FF,
                    false,
                );
                return;
            }

            match i {
                boons::WILDS => {
                    // 右侧面板：2 个星标操作
                    for slot in 0..2usize {
                        let bx = r.right() - 166.0 + slot as f32 * 80.0;
                        let info = st.and_then(|s| s.marks.get(slot)).and_then(|m| m.as_ref());
                        let slot_lbl = match info {
                            Some(m) => format!("星标{}: Y={}", slot + 1, m.y),
                            None => format!("星标{} (空)", slot + 1),
                        };
                        text_fit(d, &slot_lbl, bx, r.y + 3.0, 76.0, 0xFFC7D4EE, false);
                        let b1 = ui_theme::Rect::new(bx, r.y + 17.0, 34.0, 18.0);
                        let b2 = ui_theme::Rect::new(bx + 38.0, r.y + 17.0, 36.0, 18.0);
                        let cd = st.map(|s| s.warp_left).unwrap_or(0);
                        draw_button(d, b1, "记录", hover_in(mouse, b1, view), 0);
                        draw_button(d, b2, "传送", cd == 0 && hover_in(mouse, b2, view), if cd == 0 { 1 } else { 2 });
                        push_hit(hits, b1, view, Act::Mark(slot));
                        if cd == 0 {
                            push_hit(hits, b2, view, Act::Warp(slot));
                        }
                        if let Some(m) = info {
                            text_fit(d, &format!("{},{},{}", m.x, m.y, m.z), bx, r.y + 38.0, 74.0, 0xFF8FA3C8, false);
                        }
                    }
                    if let Some(s) = st {
                        if s.warp_left > 0 {
                            text_fit(d, &format!("传送冷却：{} 秒", s.warp_left), r.right() - 166.0, r.y + 56.0, 160.0, 0xFFFFB58A, false);
                        }
                    }
                }
                boons::STARFALL => {
                    let day_now = crate::server_day_now();
                    let used_today = st.map(|s| s.recall_day == day_now).unwrap_or(false);
                    let has_bed = st.and_then(|s| s.last_bed.as_ref()).is_some();
                    let info = if used_today {
                        ("今天已用过", 0xFF9FB0D0)
                    } else if !has_bed {
                        ("还没睡过床", 0xFFFFB58A)
                    } else {
                        ("今日可用", 0xFF6EE7A8)
                    };
                    text_fit(d, info.0, r.right() - 166.0, r.y + 24.0, 74.0, info.1, false);
                    let br = ui_theme::Rect::new(r.right() - 88.0, r.y + 18.0, 80.0, 22.0);
                    let can = !used_today && has_bed;
                    draw_button(d, br, "星引归途", can && hover_in(mouse, br, view), if can { 1 } else { 2 });
                    if can {
                        push_hit(hits, br, view, Act::Recall);
                    }
                    if let Some(bed) = st.and_then(|s| s.last_bed.as_ref()) {
                        text_fit(d, &format!("床 ({},{},{}) {}", bed.x, bed.y, bed.z, short_dim(&bed.dim)), r.right() - 166.0, r.y + 50.0, 160.0, 0xFF8FA3C8, false);
                    }
                }
                boons::HEARTH => {
                    let left = st.map(|s| s.hearth_left).unwrap_or(0);
                    if left > 0 {
                        text_fit(d, &format!("余温 {}s", left), r.right() - 112.0, r.y + 42.0, 104.0, 0xFFFFB36B, true);
                    } else {
                        text_fit(d, "进食触发", r.right() - 112.0, r.y + 42.0, 104.0, 0xFF8FA3C8, false);
                    }
                }
                _ => {
                    let tags = ["起床再生+饱食", "进食加速60s", "挖石矿提速25%", "2个星标传送", "跨维度30s抗火", "摔伤-30%+滑翔", "每天一次回床"];
                    badge(d, draw_tag_rect(r), tags[i], accent_c, true);
                }
            }
        });
    }
    scroll
}

fn draw_tag_rect(r: ui_theme::Rect) -> ui_theme::Rect {
    ui_theme::Rect::new(r.right() - 118.0, r.y + 42.0, 108.0, 17.0)
}

// ---------------------------------------------------------------------------
// 分页 4：星屑兑换
// ---------------------------------------------------------------------------

fn draw_shop_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    body: ui_theme::Rect,
    st: Option<&PlayerState>,
    scroll_in: f32,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let dust = st.map(|s| s.dust).unwrap_or(0);
    let head_h = 34.0;
    panel(draw, ui_theme::Rect::new(body.x, body.y, body.w, head_h), 0xC9A7FF, false);
    draw_item_icon(host, draw, "starguide:star_dust", body.x + 8.0, body.y + 6.0, 20.0, false);
    text_fit(draw, &format!("星屑余额：{dust}"), body.x + 34.0, body.y + 5.0, (body.w * 0.34).max(80.0), 0xFFFFD966, true);
    text_fit(draw, "用星屑换卷轴与补给 · 挖稀有矿赚星屑", body.x + 128.0, body.y + 6.0, (body.w - 138.0).max(60.0), 0xFFC7D4EE, false);
    text_fit(draw, "提示：背包里的「星屑结晶」物品右键可捏碎换成 3 点星屑", body.x + 34.0, body.y + 21.0, body.w - 42.0, 0xFF9FB4DC, false);

    let view = ui_theme::Rect::new(body.x, body.y + head_h + 6.0, body.w, (body.bottom() - body.y - head_h - 6.0).max(20.0));
    let cols = if view.w >= 540.0 { 2 } else { 1 };
    let gap = 6.0;
    let row_h = 54.0;
    let rows_n = shop::CATALOG.len().div_ceil(cols);
    let grid_h = if rows_n == 0 { 0.0 } else { rows_n as f32 * (row_h + gap) - gap };
    let max_s = (grid_h - view.h).max(0.0);
    let scroll = scroll_in.clamp(0.0, max_s);

    let col_w = (view.w - gap * (cols as f32 - 1.0)) / cols as f32;
    for idx in 0..shop::CATALOG.len() {
        let s = &shop::CATALOG[idx];
        let row_i = idx / cols;
        let col_i = idx % cols;
        let x = view.x + col_i as f32 * (col_w + gap);
        let y = view.y - scroll + row_i as f32 * (row_h + gap);
        let r = ui_theme::Rect::new(x, y, col_w, row_h);
        if r.bottom() <= view.y || r.y >= view.bottom() {
            continue;
        }
        let _ = draw.with_scissor([view.x, view.y, view.w, view.h], &mut |d| {
            let afford = shop::can_afford(dust, idx);
            panel(d, r, if afford { 0xC9A7FF } else { 0x4A5470 }, false);
            draw_item_icon(host, d, s.icon, r.x + 8.0, r.y + 8.0, 20.0, true);
            if !s.icon2.is_empty() {
                draw_item_icon(host, d, s.icon2, r.x + 14.0, r.y + 26.0, 14.0, true);
            }
            text_fit(d, &tr(host, &format!("starguide.shop.{}.name", s.id)), r.x + 38.0, r.y + 6.0, col_w - 116.0, 0xFFF0F6FF, true);
            text_fit(d, &tr(host, &format!("starguide.shop.{}.desc", s.id)), r.x + 38.0, r.y + 20.0, col_w - 116.0, 0xFFB8C6E0, false);
            text_fit(d, &format!("{} 星屑", s.cost), r.x + 38.0, r.y + 36.0, col_w - 116.0, if afford { 0xFFD966 } else { 0xFF8C7E9E }, false);

            let br = ui_theme::Rect::new(r.right() - 62.0, r.y + (r.h - 24.0) * 0.5, 54.0, 24.0);
            draw_button(d, br, "兑换", afford && hover_in(mouse, br, view), if afford { 1 } else { 2 });
            if afford {
                push_hit(hits, br, view, Act::ShopBuy(idx));
            }
        });
    }
    scroll
}

// ---------------------------------------------------------------------------
// 分页 5：星图志
// ---------------------------------------------------------------------------

fn draw_comp_tab(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    body: ui_theme::Rect,
    st: Option<&PlayerState>,
    kind_idx_in: usize,
    scroll_in: f32,
    mouse: [f32; 2],
    hits: &mut Vec<(ui_theme::Rect, Act)>,
) -> f32 {
    let kind_idx = kind_idx_in.min(3);
    let kind = compendium_gen::KINDS[kind_idx];
    let short_titles = ["生物", "方块", "群系", "物品"];
    let full_titles = [
        tr(host, "starguide.compendium.mobs"),
        tr(host, "starguide.compendium.blocks"),
        tr(host, "starguide.compendium.biomes"),
        tr(host, "starguide.compendium.items"),
    ];

    let gap = 5.0;
    let cw = (body.w - gap * 3.0) / 4.0;
    for i in 0..4 {
        let r = ui_theme::Rect::new(body.x + i as f32 * (cw + gap), body.y, cw, 24.0);
        let active = i == kind_idx;
        let hov = r.contains(mouse[0], mouse[1]);
        fill_r(draw, r, if active { rgba(0x7FD4FF, 0.22) } else if hov { rgba(0x263458, 0.85) } else { rgba(0x10182C, 0.85) });
        draw.fill([r.x, r.bottom() - 2.0, r.w, 2.0], if active { 0xFF7FD4FF } else { rgba(0x3A4A78, 0.5) });
        let lbl = if cw >= 56.0 { &full_titles[i] } else { short_titles[i] };
        text_fit(draw, lbl, r.x + 4.0, r.y + 7.0, cw - 8.0, if active { 0xFFFFFFFF } else { 0xFFB8C6E0 }, active);
        hits.push((r, Act::CompKind(i)));
    }

    let head = ui_theme::Rect::new(body.x, body.y + 30.0, body.w, 50.0);
    panel(draw, head, 0x7FD4FF, false);
    let cnt = st.map(|s| compendium::count(s, kind)).unwrap_or(0);
    let tot = compendium::total(kind);
    let pct = st.map(|s| compendium::pct(s, kind)).unwrap_or(0);
    text_fit(draw, &format!("已收集 {cnt} / {tot}   ({pct}%)"), head.x + 10.0, head.y + 6.0, head.w - 20.0, 0xFFEAF2FF, true);
    bar(draw, head.x + 10.0, head.y + 20.0, head.w - 20.0, 5.0, if tot > 0 { cnt as f32 / tot as f32 } else { 0.0 }, 0x7FD4FF);

    let mut mx = head.x + 10.0;
    for mi in 0..3 {
        let mp = compendium_gen::MILESTONES[mi];
        let dust = compendium_gen::MILESTONE_DUST[mi];
        let claimed = st.map(|s| compendium::milestone_claimed(s, kind, mi)).unwrap_or(false);
        let reached = st.map(|s| compendium::milestone_reached(s, kind, mi)).unwrap_or(false);
        let lbl = format!("{}% +{}星屑{}", mp, dust, if claimed { " √" } else { "" });
        let bw = draw.text_width(&lbl) + 16.0;
        let bcol = if claimed { 0xFFD966 } else if reached { 0x6EE7A8 } else { 0x667394 };
        badge(draw, ui_theme::Rect::new(mx, head.y + 30.0, bw.min(head.right() - mx - 8.0).max(20.0), 15.0), &lbl, bcol, claimed || reached);
        mx += bw + 8.0;
        if mx > head.right() - 60.0 {
            break;
        }
    }

    let view = ui_theme::Rect::new(body.x, head.bottom() + 6.0, body.w, (body.bottom() - head.bottom() - 6.0).max(20.0));
    let entries = compendium_gen::entries(kind);
    let cols = if view.w >= 500.0 { 4 } else if view.w >= 330.0 { 3 } else { 2 };
    let gap = 5.0;
    let cell_h = 30.0;
    let rows_n = entries.len().div_ceil(cols);
    let grid_h = if rows_n == 0 { 0.0 } else { rows_n as f32 * (cell_h + gap) - gap };
    let max_s = (grid_h - view.h).max(0.0);
    let scroll = scroll_in.clamp(0.0, max_s);
    let cell_w = (view.w - gap * (cols as f32 - 1.0)) / cols as f32;

    let mut hovered_tip: Option<(String, String)> = None;

    for (idx, &id) in entries.iter().enumerate() {
        let row_i = idx / cols;
        let col_i = idx % cols;
        let x = view.x + col_i as f32 * (cell_w + gap);
        let y = view.y - scroll + row_i as f32 * (cell_h + gap);
        let r = ui_theme::Rect::new(x, y, cell_w, cell_h);
        if r.bottom() <= view.y || r.y >= view.bottom() {
            continue;
        }
        let seen = st.map(|s| compendium::is_seen(s, id)).unwrap_or(false);
        let hov = hover_in(mouse, r, view);
        if hov {
            let st_str = if seen { "已收录" } else { "未发现" };
            hovered_tip = Some((format!("{} ({})", comp_label(host, id), id), st_str.to_string()));
        }
        let icon: &str = if kind == "mobs" {
            mob_icon(id)
        } else if kind == "biomes" {
            biome_icon(id)
        } else {
            id
        };
        let label = comp_label(host, id);
        let _ = draw.with_scissor([view.x, view.y, view.w, view.h], &mut |d| {
            let bg = if seen {
                if hov { rgba(0x2E4668, 0.85) } else { rgba(0x1C2B48, 0.85) }
            } else if hov {
                rgba(0x182238, 0.9)
            } else {
                rgba(0x0D1424, 0.85)
            };
            fill_r(d, r, bg);
            let border = if seen { rgba(0x7FD4FF, if hov { 0.95 } else { 0.45 }) } else { rgba(0x344264, 0.55) };
            d.fill([r.x, r.y, r.w, 1.0], border);
            d.fill([r.x, r.bottom() - 1.0, r.w, 1.0], border);

            draw_item_icon(host, d, icon, r.x + 4.0, r.y + 6.0, 17.0, false);
            if !seen {
                d.fill([r.x + 3.0, r.y + 5.0, 19.0, 19.0], rgba(0x0A1020, 0.62));
            }
            text_fit(d, &label, r.x + 25.0, r.y + 10.0, cell_w - 28.0, if seen { 0xFFEAF2FF } else { 0xFF7584A4 }, false);
        });
    }

    if let Some((name, st_str)) = hovered_tip {
        let t1 = Text::literal(name);
        let t2 = Text::literal(st_str);
        let _ = draw.gui_tooltip(&[t1, t2], [mouse[0] + 10.0, mouse[1] + 10.0]);
    }
    scroll
}

fn mob_icon(id: &str) -> &'static str {
    let key = id.strip_prefix("minecraft:").unwrap_or(id);
    compendium_gen::icon_for_mob(key).unwrap_or("minecraft:zombie_spawn_egg")
}

fn biome_icon(id: &str) -> &'static str {
    let key = id.strip_prefix("minecraft:").unwrap_or(id);
    compendium_gen::icon_for_biome(key).unwrap_or("minecraft:grass_block")
}
