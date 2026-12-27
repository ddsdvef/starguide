//! 「现在该看什么」——纯逻辑（不依赖 mod_api，可 `cargo test`）。
//!
//! 设计支柱 P1「下一步永远清楚」需要一个**唯一答案**：
//! HUD 的一行、`/starguide progress` 的那句话、星图屏默认选中的任务，
//! 都从 `focus()` 取同一个结果，就不会出现「HUD 说 A、星图说 B」。
//!
//! 这里只算结构（任务下标 / 步骤下标 / 计数），文案在 lang 里拼。

use crate::engine;
use crate::pack_gen::{QuestDef, CHAPTERS, QUESTS};
use crate::quest::Tier;
use crate::state::PlayerState;

/// 当前该盯着的任务 + 它的当前必需步。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    /// `QUESTS` 下标
    pub quest: u16,
    /// 步骤下标（任务内）
    pub step: u8,
    /// 已计数（已封顶到 `need`）
    pub cur: u32,
    /// 需要多少
    pub need: u32,
    /// 章节下标（`CHAPTERS`）
    pub chapter: usize,
}

/// 某任务属于哪一章。
pub fn chapter_of(q: &QuestDef) -> usize {
    CHAPTERS.iter().position(|c| c.id == q.chapter).unwrap_or(0)
}

/// 某任务的「当前必需步」：(步骤下标, 已计数, 需要)。
pub fn current(q: &QuestDef, st: &PlayerState, qi: u16) -> Option<(u8, u32, u32)> {
    let si = engine::current_required(q, st, qi)?;
    let need = q.steps[si].objective.count();
    let cur = engine::count_of(st, qi, si as u8).min(need);
    Some((si as u8, cur, need))
}

/// 单个任务能不能当作焦点（必须真的在活跃、且有没做完的必需步）。
fn focus_of(st: &PlayerState, qi: u16) -> Option<Focus> {
    let q = QUESTS.get(qi as usize)?;
    if !engine::is_active(st, qi) {
        return None;
    }
    let (step, cur, need) = current(q, st, qi)?;
    Some(Focus { quest: qi, step, cur, need, chapter: chapter_of(q) })
}

/// 现在最该看的那一条：
///
/// 1. 被追踪的（`st.track`，且确实还活跃）；
/// 2. 否则第一条活跃的**主线**；
/// 3. 否则第一条活跃的**支线**。
pub fn focus(st: &PlayerState) -> Option<Focus> {
    if st.track >= 0 {
        if let Some(f) = focus_of(st, st.track as u16) {
            return Some(f);
        }
    }
    let mut best: Option<Focus> = None;
    for (i, q) in QUESTS.iter().enumerate() {
        let Some(f) = focus_of(st, i as u16) else { continue };
        match best {
            None => best = Some(f),
            Some(b) => {
                let best_is_main = QUESTS.get(b.quest as usize).map(|x| x.tier == Tier::Main).unwrap_or(false);
                if q.tier == Tier::Main && !best_is_main {
                    best = Some(f);
                }
            }
        }
    }
    best
}

/// 当前所有活跃任务：主线在前、支线在后，各自按 `QUESTS` 顺序。
pub fn active(st: &PlayerState) -> Vec<u16> {
    let mut main = Vec::new();
    let mut side = Vec::new();
    for (i, q) in QUESTS.iter().enumerate() {
        if !engine::is_active(st, i as u16) {
            continue;
        }
        match q.tier {
            Tier::Main => main.push(i as u16),
            Tier::Side => side.push(i as u16),
        }
    }
    main.extend(side);
    main
}

/// 某任务的进度：
/// - 普通任务 = (已完成的必需步, 必需步总数)（可选步不计入分母）；
/// - 星核（无步骤）= (已完成的前置数, 前置总数)。
pub fn step_progress(q: &QuestDef, st: &PlayerState, qi: u16) -> (u32, u32) {
    if q.chapter_star {
        let total = q.requires.len() as u32;
        let done = q
            .requires
            .iter()
            .filter(|r| engine::quest_index(r).map(|i| st.is_done(i as usize)).unwrap_or(false))
            .count() as u32;
        return (done, total);
    }
    let mut done = 0;
    let mut total = 0;
    for (i, s) in q.steps.iter().enumerate() {
        if s.optional {
            continue;
        }
        total += 1;
        if engine::complete(&s.objective, engine::count_of(st, qi, i as u8)) {
            done += 1;
        }
    }
    (done, total)
}

/// 进度条：`bar(3, 8, 8)` → `"███░░░░░"`。`need == 0` 视为已满。
pub fn bar(cur: u32, need: u32, width: usize) -> String {
    let w = width.max(1);
    let filled = if need == 0 {
        w
    } else {
        ((cur.min(need) as u64 * w as u64) / need as u64) as usize
    };
    let mut s = String::with_capacity(w * 3);
    for i in 0..w {
        s.push(if i < filled { '█' } else { '░' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{apply_trigger, quest_index, settle};
    use crate::engine::Trig;

    fn in_tag(tag: &str, id: &str) -> bool {
        match tag {
            "minecraft:logs" => id.ends_with("_log"),
            _ => false,
        }
    }

    /// 走一遍第 1 章的第一步（砍 8 根原木 + 做工作台）→ 此时第 1 章主线/两条支线都在活跃。
    fn after_first_quest() -> PlayerState {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &in_tag, 1);
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:crafting_table", n: 1 }, &in_tag, 2);
        st
    }

    #[test]
    fn focus_is_the_main_quest_until_something_is_tracked() {
        let mut st = after_first_quest();
        let f = focus(&st).expect("focus");
        assert_eq!(f.quest, quest_index("dawn_stone_tools").unwrap(), "main quest first");
        assert_eq!(f.step, 0, "first required step");
        assert_eq!((f.cur, f.need), (0, 1), "craft a wooden pickaxe");
        assert_eq!(f.chapter, 0);

        // 追踪一条支线 → 焦点立刻切过去
        let side = quest_index("dawn_first_night").unwrap();
        st.track = side as i32;
        let f = focus(&st).expect("focus");
        assert_eq!(f.quest, side);
        assert_eq!(QUESTS[f.quest as usize].tier, Tier::Side);
    }

    #[test]
    fn tracking_a_finished_quest_falls_back_to_the_main_line() {
        let mut st = after_first_quest();
        let done = quest_index("dawn_first_tree").unwrap();
        st.track = done as i32;
        let f = focus(&st).expect("focus");
        assert_eq!(f.quest, quest_index("dawn_stone_tools").unwrap());
    }

    #[test]
    fn active_lists_main_before_side() {
        let st = after_first_quest();
        let list = active(&st);
        assert_eq!(list.len(), 3, "1 main + 2 sides");
        assert_eq!(QUESTS[list[0] as usize].tier, Tier::Main);
        assert!(list[1..].iter().all(|i| QUESTS[*i as usize].tier == Tier::Side));
    }

    #[test]
    fn step_progress_ignores_optional_steps() {
        let st = after_first_quest();
        let qi = quest_index("dawn_first_night").unwrap();
        let q = &QUESTS[qi as usize];
        let (done, total) = step_progress(q, &st, qi);
        assert_eq!(total, q.steps.iter().filter(|s| !s.optional).count() as u32);
        assert_eq!(done, 0);
        // 星核：进度 = 前置完成数
        let star = quest_index("dawn_lit").unwrap();
        let (d, t) = step_progress(&QUESTS[star as usize], &st, star);
        assert_eq!(t, QUESTS[star as usize].requires.len() as u32);
        assert!(d < t, "chapter 1 is not lit yet");
    }

    #[test]
    fn bar_is_proportional_and_clamped() {
        assert_eq!(bar(0, 8, 4), "░░░░");
        assert_eq!(bar(8, 8, 4), "████");
        assert_eq!(bar(99, 8, 4), "████", "over-filled clamps");
        assert_eq!(bar(3, 8, 8), "███░░░░░");
        assert_eq!(bar(1, 3, 6), "██░░░░");
        assert_eq!(bar(0, 0, 3), "███", "need 0 counts as full");
        assert_eq!(bar(0, 5, 0).chars().count(), 1, "width 0 still draws one cell");
    }

    #[test]
    fn every_quest_maps_to_a_real_chapter() {
        for (i, q) in QUESTS.iter().enumerate() {
            let ci = chapter_of(q);
            assert_eq!(CHAPTERS[ci].id, q.chapter, "quest #{i} {}", q.id);
        }
    }
}
