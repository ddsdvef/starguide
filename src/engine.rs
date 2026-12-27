//! 推进引擎（纯逻辑，不依赖 mod_api，可 `cargo test`）。
//!
//! 两层：
//! 1. `advance()` —— 一次触发 vs 一个步骤目标 → 新计数（封顶）。
//! 2. `apply_trigger()` / `settle()` —— 把它套到「活跃步骤」上，处理完成、
//!    星核点亮、任务激活（1 主线 + 2 支线）。
//!
//! 约定：
//! - 任务里**只有第一个没达标的必需步**在计数；可选步（`optional: true`）并行计数。
//! - 计步条目留在 `PlayerState::active` 里（完成的任务整条丢掉）。
//! - `chapter_star` 任务没有步骤：`requires` 全完成即在 `settle()` 里自动点亮。

use crate::pack_gen::{QuestDef, CHAPTERS, QUESTS};
use crate::quest::{Obj, Target, Tier};
use crate::state::PlayerState;

/// 归一化后的一次触发。`n` 是本次数量（shift 连做可能 > 1）。
#[derive(Clone, Copy, Debug)]
pub enum Trig<'a> {
    Pick { block: &'a str, n: u32 },
    Place { block: &'a str, n: u32 },
    Craft { item: &'a str, n: u32 },
    Smelt { item: &'a str, n: u32 },
    Kill { entity: &'a str, n: u32 },
    Eat { item: &'a str, n: u32 },
    Trade { n: u32 },
    Fish { n: u32 },
    Sleep { n: u32 },
    Tame { n: u32 },
    Enchant { n: u32 },
    Brew { n: u32 },
    Biome { biome: &'a str },
    Dimension { to: &'a str },
    Y { y: i32 },
    Distance { blocks: u32 },
    Advancement { id: &'a str },
    Days { n: u32 },
    Have { item: &'a str, count: u32 },
    Obtain { item: &'a str, gained: u32 },
    XpLevel { level: i32 },
    Stat { id: &'a str, n: u32 },
    Chapter { chapter: &'a str },
}

/// 若 `trig` 命中 `obj`，返回该步的新计数（已封顶到 `obj.count()`）；不命中返回 `None`。
///
/// `in_tag(tag, id)` 由调用方按注册表提供（方块/物品/实体/群系各自查自己的标签）。
pub fn advance(obj: &Obj, cur: u32, trig: &Trig<'_>, in_tag: &dyn Fn(&str, &str) -> bool) -> Option<u32> {
    advance_to(obj, cur, obj.count(), trig, in_tag)
}

/// 同 `advance`，但封顶用调用方给的 `cap`。
///
/// 委托的目标计数是压出来的区间值，不等于 `obj.count()`（数据里的下限），
/// 所以委托得能把上限传进来。
pub fn advance_to(
    obj: &Obj,
    cur: u32,
    cap: u32,
    trig: &Trig<'_>,
    in_tag: &dyn Fn(&str, &str) -> bool,
) -> Option<u32> {
    let bump = |n: u32| Some(cap.min(cur.saturating_add(n)));
    let hit = |t: &Target, id: &str| t.matches(id, in_tag);

    match (obj, trig) {
        (Obj::Pick { block, .. }, Trig::Pick { block: b, n }) if hit(block, b) => bump(*n),
        (Obj::Place { block, .. }, Trig::Place { block: b, n }) if hit(block, b) => bump(*n),
        (Obj::Craft { item, .. }, Trig::Craft { item: i, n }) if hit(item, i) => bump(*n),
        (Obj::Smelt { item, .. }, Trig::Smelt { item: i, n }) if hit(item, i) => bump(*n),
        (Obj::Kill { entity, .. }, Trig::Kill { entity: e, n }) if hit(entity, e) => bump(*n),
        (Obj::Eat { item, .. }, Trig::Eat { item: i, n }) if hit(item, i) => bump(*n),

        (Obj::Trade { .. }, Trig::Trade { n }) => bump(*n),
        (Obj::Fish { .. }, Trig::Fish { n }) => bump(*n),
        (Obj::Sleep { .. }, Trig::Sleep { n }) => bump(*n),
        (Obj::Tame { .. }, Trig::Tame { n }) => bump(*n),
        (Obj::Enchant { .. }, Trig::Enchant { n }) => bump(*n),
        (Obj::Brew { .. }, Trig::Brew { n }) => bump(*n),
        (Obj::DaysSurvived { .. }, Trig::Days { n }) => bump(*n),

        (Obj::VisitBiome { biome, .. }, Trig::Biome { biome: b }) if hit(biome, b) => bump(1),
        (Obj::EnterDimension(d), Trig::Dimension { to }) if *d == *to => Some(1),
        (Obj::Advancement(id), Trig::Advancement { id: a }) if *id == *a => Some(1),
        (Obj::ChapterLit(c), Trig::Chapter { chapter }) if *c == *chapter => Some(1),
        (Obj::Stat { id, .. }, Trig::Stat { id: s, n }) if *id == *s => bump(*n),

        (Obj::ReachY { y, below }, Trig::Y { y: py }) => {
            let ok = if *below { *py <= *y } else { *py >= *y };
            if ok { Some(cap) } else { None }
        }
        (Obj::DistanceFromSpawn { min }, Trig::Distance { blocks }) => {
            if blocks >= min { Some(cap) } else { None }
        }
        (Obj::XpLevel { level }, Trig::XpLevel { level: l }) => {
            if l >= level { Some(cap) } else { None }
        }

        // 「持有」取当前/峰值；「累计获得」加净增（调用方已扣掉丢弃）
        (Obj::Have { item, .. }, Trig::Have { item: i, count }) if hit(item, i) => {
            Some(cap.min(cur.max(*count)))
        }
        (Obj::Obtain { item, .. }, Trig::Obtain { item: i, gained }) if hit(item, i) => bump(*gained),

        _ => None,
    }
}

/// 这一步是否达标。
pub fn complete(obj: &Obj, cur: u32) -> bool {
    cur >= obj.count()
}

// ============================================================================
// 状态机
// ============================================================================

/// 一次推进产出的「事件」，交给奖励/表现层消费。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// 刚刚达标的步骤（任务下标, 步骤下标）
    pub steps_done: Vec<(u16, u8)>,
    /// 刚刚完成的任务（QUESTS 下标）
    pub quests_done: Vec<u16>,
    /// 刚刚点亮的章节（CHAPTERS 下标）
    pub chapters_lit: Vec<u8>,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn is_empty(&self) -> bool {
        self.steps_done.is_empty() && self.quests_done.is_empty() && self.chapters_lit.is_empty()
    }

    /// 合入另一批事件（一次 pump 里多次触发 + settle 的尾巴）。
    /// 排序去重：同一步被两个触发同时打满时只算一次。
    pub fn merge(&mut self, other: Progress) {
        self.steps_done.extend(other.steps_done);
        self.quests_done.extend(other.quests_done);
        self.chapters_lit.extend(other.chapters_lit);
        self.steps_done.sort_unstable();
        self.steps_done.dedup();
        self.quests_done.sort_unstable();
        self.quests_done.dedup();
        self.chapters_lit.sort_unstable();
        self.chapters_lit.dedup();
    }
}

pub fn quest_index(id: &str) -> Option<u16> {
    QUESTS.iter().position(|q| q.id == id).map(|i| i as u16)
}

pub fn chapter_index(id: &str) -> Option<usize> {
    CHAPTERS.iter().position(|c| c.id == id)
}

/// 某任务某步的当前计数（没有活跃记录 = 0）。
pub fn count_of(st: &PlayerState, quest: u16, step: u8) -> u32 {
    st.active
        .iter()
        .find(|a| a.quest == quest && a.step == step)
        .map(|a| a.count)
        .unwrap_or(0)
}

/// 任务是否处于活跃（有任一步的计数条目）。
pub fn is_active(st: &PlayerState, quest: u16) -> bool {
    st.active.iter().any(|a| a.quest == quest)
}

/// 当前「该做」的必需步骤：按顺序第一个没达标的必需步。
pub fn current_required(q: &QuestDef, st: &PlayerState, qi: u16) -> Option<usize> {
    for (i, s) in q.steps.iter().enumerate() {
        if s.optional {
            continue;
        }
        if !complete(&s.objective, count_of(st, qi, i as u8)) {
            return Some(i);
        }
    }
    None
}

/// 所有必需步都达标？
pub fn quest_ready(q: &QuestDef, st: &PlayerState, qi: u16) -> bool {
    q.steps
        .iter()
        .enumerate()
        .all(|(i, s)| s.optional || complete(&s.objective, count_of(st, qi, i as u8)))
}

/// 前置任务是否都已完成。`requires` 里出现未知 id 视为未满足（校验器本应拦住它）。
fn requires_met(st: &PlayerState, q: &QuestDef) -> bool {
    q.requires
        .iter()
        .all(|r| quest_index(r).map(|ri| st.is_done(ri as usize)).unwrap_or(false))
}

/// 章节是否已开放：第 0 章永远开放；以后要求上一章点亮。
fn chapter_open(st: &PlayerState, ci: usize) -> bool {
    ci == 0 || st.chapter_lit(ci - 1)
}

/// 结算：① 星核任务满足前置即点亮；② 把可接的任务激活（每章最多 1 主线 + 2 支线）。
///
/// 没有新东西时返回空的 `Progress`（幂等）。
pub fn settle(st: &mut PlayerState, now: u32) -> Progress {
    let mut p = Progress::new();

    // ① 星核（无步骤，requires 全完成就点亮）
    for (i, q) in QUESTS.iter().enumerate() {
        if !q.chapter_star || st.is_done(i) {
            continue;
        }
        if !requires_met(st, q) {
            continue;
        }
        st.mark_done(i);
        p.quests_done.push(i as u16);
        if let Some(ci) = chapter_index(q.chapter) {
            if st.light_chapter(ci) {
                p.chapters_lit.push(ci as u8);
            }
        }
    }

    // ② 激活可接任务
    for (ci, ch) in CHAPTERS.iter().enumerate() {
        if st.chapter_lit(ci) || !chapter_open(st, ci) {
            continue;
        }
        let (mut mains, mut sides) = (0u8, 0u8);
        for (i, q) in QUESTS.iter().enumerate() {
            if q.chapter != ch.id || q.chapter_star || !is_active(st, i as u16) {
                continue;
            }
            match q.tier {
                Tier::Main => mains += 1,
                Tier::Side => sides += 1,
            }
        }
        for (i, q) in QUESTS.iter().enumerate() {
            let qi = i as u16;
            if q.chapter != ch.id || q.chapter_star || q.steps.is_empty() {
                continue;
            }
            if st.is_done(i) || is_active(st, qi) || !requires_met(st, q) {
                continue;
            }
            let room = match q.tier {
                Tier::Main => mains == 0,
                Tier::Side => sides < 2,
            };
            if !room {
                continue;
            }
            // 激活标记：step 0 的 0 计数条目（计数本身由后续触发填）
            st.step_mut(qi, 0, now);
            match q.tier {
                Tier::Main => mains += 1,
                Tier::Side => sides += 1,
            }
        }
    }
    p
}

/// 把一次触发喂给状态：更新活跃步骤的计数 → 完成判定 → `settle`。
pub fn apply_trigger(
    st: &mut PlayerState,
    trig: &Trig<'_>,
    in_tag: &dyn Fn(&str, &str) -> bool,
    now: u32,
) -> Progress {
    let mut p = Progress::new();

    // 本次涉及的任务（去重、排序，保证确定性）
    let mut active_quests: Vec<u16> = st.active.iter().map(|a| a.quest).collect();
    active_quests.sort_unstable();
    active_quests.dedup();

    for qi in active_quests {
        let Some(q) = QUESTS.get(qi as usize) else {
            continue;
        };

        // 可选步：并行计数
        for (si, s) in q.steps.iter().enumerate() {
            if !s.optional {
                continue;
            }
            let cur = count_of(st, qi, si as u8);
            if let Some(new) = advance(&s.objective, cur, trig, in_tag) {
                if new > cur {
                    let a = st.step_mut(qi, si as u8, now);
                    a.count = new;
                    a.started = now; // 有进展 → 提示计时归零
                    a.hinted = 0;
                }
                if new >= s.objective.count() && cur < s.objective.count() {
                    p.steps_done.push((qi, si as u8));
                }
            }
        }

        // 当前必需步
        if let Some(si) = current_required(q, st, qi) {
            let s = &q.steps[si];
            let cur = count_of(st, qi, si as u8);
            if let Some(new) = advance(&s.objective, cur, trig, in_tag) {
                if new > cur {
                    let a = st.step_mut(qi, si as u8, now);
                    a.count = new;
                    a.started = now; // 有进展 → 提示计时归零
                    a.hinted = 0;
                }
                if new >= s.objective.count() && cur < s.objective.count() {
                    p.steps_done.push((qi, si as u8));
                }
            }
        }

        // 任务完成？
        if !st.is_done(qi as usize) && quest_ready(q, st, qi) {
            st.mark_done(qi as usize);
            st.drop_active(qi);
            p.quests_done.push(qi);
        }
    }

    let tail = settle(st, now);
    p.quests_done.extend(tail.quests_done);
    p.chapters_lit.extend(tail.chapters_lit);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::Target;

    fn tag_in(tag: &str, id: &str) -> bool {
        match tag {
            "minecraft:logs" => id.ends_with("_log") || id.ends_with("_stem"),
            "minecraft:redstone_ores" => id.contains("redstone_ore"),
            "starguide:wilds_biomes" => id == "minecraft:desert" || id == "minecraft:jungle",
            "starguide:food" => id == "minecraft:bread" || id == "minecraft:apple",
            "minecraft:beds" => id.ends_with("_bed"),
            "starguide:iron_armor" => id.starts_with("minecraft:iron_") && (id.ends_with("helmet") || id.ends_with("chestplate") || id.ends_with("leggings") || id.ends_with("boots")),
            "starguide:bounty_hostiles" => id == "minecraft:zombie" || id == "minecraft:creeper",
            "minecraft:base_stone_overworld" => id == "minecraft:stone" || id == "minecraft:deepslate",
            _ => false,
        }
    }

    fn qi(id: &str) -> u16 {
        quest_index(id).unwrap_or_else(|| panic!("no quest {id}"))
    }

    #[test]
    fn pack_chapters_are_ordered() {
        for (i, c) in CHAPTERS.iter().enumerate() {
            assert_eq!(c.order as usize, i + 1, "chapter order must be 1..n");
        }
    }

    #[test]
    fn complete_a_quest_and_unlock_next() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        assert!(is_active(&st, qi("dawn_first_tree")), "first main quest auto-activates");

        // 砍 8 根原木：第一步完成，但任务还没完成
        let p = apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in, 10);
        assert_eq!(p.steps_done, vec![(qi("dawn_first_tree"), 0)]);
        assert!(p.quests_done.is_empty());
        assert!(current_required(&QUESTS[qi("dawn_first_tree") as usize], &st, qi("dawn_first_tree")) == Some(1));

        // 再做工作台：任务完成 → settle 激活同章主线与两条支线
        let p = apply_trigger(&mut st, &Trig::Craft { item: "minecraft:crafting_table", n: 1 }, &tag_in, 20);
        assert_eq!(p.quests_done, vec![qi("dawn_first_tree")]);
        assert!(!is_active(&st, qi("dawn_first_tree")), "finished quest drops its counters");
        assert!(is_active(&st, qi("dawn_stone_tools")));
        assert!(is_active(&st, qi("dawn_first_night")));
        assert!(is_active(&st, qi("dawn_belly")));
        // 支线上限 2 条：第三条支线不会被激活（这里只有两条支线，成立）
        let sides = ["dawn_first_night", "dawn_belly"].iter().filter(|s| is_active(&st, qi(s))).count();
        assert_eq!(sides, 2);
    }

    #[test]
    fn only_the_current_required_step_counts() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in, 10);
        // 现在在等「工作台」；再砍木头不该有任何推进
        let p = apply_trigger(&mut st, &Trig::Pick { block: "minecraft:spruce_log", n: 8 }, &tag_in, 11);
        assert!(p.is_empty(), "later steps must not count before the current one is done");
    }

    #[test]
    fn chapter_one_lights_after_main_and_one_side() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        // Q1
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in, 1);
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:crafting_table", n: 1 }, &tag_in, 2);
        // Q2 主线：木镐 → 挖石头 → 石镐
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:wooden_pickaxe", n: 1 }, &tag_in, 3);
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:stone", n: 3 }, &tag_in, 4);
        let p = apply_trigger(&mut st, &Trig::Craft { item: "minecraft:stone_pickaxe", n: 1 }, &tag_in, 5);
        assert!(p.quests_done.contains(&qi("dawn_stone_tools")));
        assert!(!st.chapter_lit(0), "chapter star still waits for its side quest");

        // 支线：床 + 睡一觉
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:white_bed", n: 1 }, &tag_in, 6);
        let p = apply_trigger(&mut st, &Trig::Sleep { n: 1 }, &tag_in, 7);
        assert!(p.quests_done.contains(&qi("dawn_first_night")));
        assert_eq!(p.quests_done.contains(&qi("dawn_lit")), true, "chapter star settles in the same call");
        assert!(st.chapter_lit(0), "dawn is lit");
        // 点亮后出现下一章第一条主线
        assert!(is_active(&st, qi("hearth_furnace")), "next chapter main quest activates");
    }

    #[test]
    fn optional_step_reports_but_does_not_block() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in, 1);
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:crafting_table", n: 1 }, &tag_in, 2);
        // 支线「第一夜」激活后：可选步（插 4 个火把）可以单独完成
        let p = apply_trigger(&mut st, &Trig::Place { block: "minecraft:torch", n: 4 }, &tag_in, 3);
        assert!(p.steps_done.contains(&(qi("dawn_first_night"), 2)), "optional step counts in parallel");
        // 但任务没完成（床还没做）
        assert!(!st.is_done(qi("dawn_first_night") as usize));
    }

    #[test]
    fn counters_cap_and_repeat_is_idempotent() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        let a = apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 100 }, &tag_in, 1);
        let b = apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 100 }, &tag_in, 2);
        assert_eq!(a.steps_done.len(), 1, "first trigger completes the step");
        assert!(b.is_empty(), "second trigger does nothing");
        assert_eq!(count_of(&st, qi("dawn_first_tree"), 0), 8, "capped at 8");
        // 换一种 tag 里的木头也算同一目标
        assert_eq!(
            advance(&Obj::Pick { block: Target::Tag("minecraft:logs"), count: 8 }, 0,
                    &Trig::Pick { block: "minecraft:birch_log", n: 1 }, &tag_in),
            Some(1)
        );
    }

    #[test]
    fn side_limit_is_two() {
        let mut st = PlayerState::default();
        settle(&mut st, 0);
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in, 1);
        apply_trigger(&mut st, &Trig::Craft { item: "minecraft:crafting_table", n: 1 }, &tag_in, 2);
        // 完成一条支线后，后面章节的支线才会被激活；这里只验证同章不会超过 2 条
        let sides = QUESTS
            .iter()
            .enumerate()
            .filter(|(i, q)| q.tier == Tier::Side && is_active(&st, *i as u16))
            .count();
        assert!(sides <= 2, "side quests active: {sides}");
    }

    #[test]
    fn advance_to_uses_the_callers_cap() {
        let obj = Obj::Pick { block: Target::Tag("minecraft:logs"), count: 24 };
        // 压到 30：过了数据里的下限 24 还能继续加
        assert_eq!(
            advance_to(&obj, 20, 30, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in),
            Some(28)
        );
        assert_eq!(
            advance_to(&obj, 26, 30, &Trig::Pick { block: "minecraft:oak_log", n: 8 }, &tag_in),
            Some(30),
            "capped at the caller's target"
        );
        // 压到 10（比下限小）：一次就封顶
        assert_eq!(
            advance_to(&obj, 0, 10, &Trig::Pick { block: "minecraft:oak_log", n: 99 }, &tag_in),
            Some(10)
        );
        // 原封不动的 advance 还是按 obj.count()
        assert_eq!(
            advance(&obj, 0, &Trig::Pick { block: "minecraft:oak_log", n: 99 }, &tag_in),
            Some(24)
        );
    }

    #[test]
    fn progress_resets_the_hint_clock() {
        let mut st = PlayerState::default();
        settle(&mut st, 100);
        let q = qi("dawn_first_tree");
        apply_trigger(&mut st, &Trig::Pick { block: "minecraft:oak_log", n: 3 }, &tag_in, 500);
        let a = st.active.iter().find(|a| a.quest == q && a.step == 0).expect("step 0");
        assert_eq!(a.count, 3);
        assert_eq!(a.started, 500, "progress restarts the hint clock");
        assert_eq!(a.hinted, 0);
    }

    #[test]
    fn merge_keeps_events_unique() {
        let mut a = Progress::new();
        a.quests_done.push(7);
        a.steps_done.push((3, 1));
        let mut b = Progress::new();
        b.quests_done.push(7);
        b.chapters_lit.push(2);
        a.merge(b);
        assert_eq!(a.quests_done, vec![7]);
        assert_eq!(a.steps_done, vec![(3, 1)]);
        assert_eq!(a.chapters_lit, vec![2]);
    }
}
