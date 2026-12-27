//! 星引 Starguide —— 任务数据模型（纯逻辑，不依赖 mod_api，可单独 `cargo test`）。
//!
//! 静态数据在 `pack_gen.rs`（由 tools/gen_pack_rs.py 从 data/starguide/quests/core.json 生成）。

/// 任务层级。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    Main,
    Side,
}

/// 目标物：具体 id 或标签（`#namespace:path`，生成器会去掉 `#` 并记成 Tag）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Id(&'static str),
    Tag(&'static str),
}

impl Target {
    pub fn is_tag(&self) -> bool {
        matches!(self, Target::Tag(_))
    }

    /// 原始字符串（不含 `#`）。
    pub fn raw(&self) -> &'static str {
        match self {
            Target::Id(s) | Target::Tag(s) => s,
        }
    }

    /// `in_tag(tag, id)` 由调用方提供（方块/物品/实体/群系各自的标签查询）。
    pub fn matches(&self, id: &str, in_tag: &dyn Fn(&str, &str) -> bool) -> bool {
        match self {
            Target::Id(s) => *s == id,
            Target::Tag(t) => in_tag(t, id),
        }
    }
}

/// 一个步骤的目标。`count()` 给出封顶值；布尔类目标为 1。
#[derive(Clone, Copy, Debug)]
pub enum Obj {
    Pick { block: Target, count: u32 },
    Place { block: Target, count: u32 },
    Craft { item: Target, count: u32 },
    Smelt { item: Target, count: u32 },
    Have { item: Target, count: u32 },
    Obtain { item: Target, count: u32 },
    Kill { entity: Target, count: u32 },
    Eat { item: Target, count: u32 },
    VisitBiome { biome: Target, count: u32, distinct: bool },
    EnterDimension(&'static str),
    ReachY { y: i32, below: bool },
    DistanceFromSpawn { min: u32 },
    Advancement(&'static str),
    Trade { count: u32 },
    Fish { count: u32 },
    Sleep { count: u32 },
    Tame { count: u32 },
    Enchant { count: u32 },
    Brew { count: u32 },
    DaysSurvived { count: u32 },
    ChapterLit(&'static str),
    Stat { id: &'static str, count: u32 },
    XpLevel { level: i32 },
}

impl Obj {
    /// 这一目标需要计数到多少（封顶值）。
    pub fn count(&self) -> u32 {
        match *self {
            Obj::Pick { count, .. }
            | Obj::Place { count, .. }
            | Obj::Craft { count, .. }
            | Obj::Smelt { count, .. }
            | Obj::Have { count, .. }
            | Obj::Obtain { count, .. }
            | Obj::Kill { count, .. }
            | Obj::Eat { count, .. }
            | Obj::VisitBiome { count, .. }
            | Obj::Trade { count }
            | Obj::Fish { count }
            | Obj::Sleep { count }
            | Obj::Tame { count }
            | Obj::Enchant { count }
            | Obj::Brew { count }
            | Obj::DaysSurvived { count }
            | Obj::Stat { count, .. } => count,
            Obj::EnterDimension(_)
            | Obj::Advancement(_)
            | Obj::ChapterLit(_) => 1,
            Obj::ReachY { .. } => 1,
            Obj::DistanceFromSpawn { min } => min,
            Obj::XpLevel { level } => level.max(0) as u32,
        }
    }

    /// 位置类目标需要服务端节流采样（`server_tick` 每 10 tick）。
    pub fn needs_sampling(&self) -> bool {
        matches!(
            self,
            Obj::VisitBiome { .. }
                | Obj::ReachY { .. }
                | Obj::DistanceFromSpawn { .. }
                | Obj::XpLevel { .. }
        )
    }

    /// 物品类目标需要背包差分（`inv::diff`，读 0..42 非空槽）。
    pub fn needs_inventory(&self) -> bool {
        matches!(
            self,
            Obj::Have { .. } | Obj::Obtain { .. } | Obj::Craft { .. } | Obj::Smelt { .. } | Obj::Eat { .. }
        )
    }
}

/// 奖励（任务完成时自动发放；`choice` 三选一走 `/starguide claim`）。
#[derive(Clone, Copy, Debug)]
pub enum Reward {
    Xp(u32),
    Currency(u32),
    Item { item: Target, count: u32 },
    Effect { effect: &'static str, seconds: u32, amplifier: u32 },
    Boon(&'static str),
}

/// 七条星辉，顺序即 `PlayerState::boons` 的位序（与 pack 的 boon id 对齐）。
pub const BOONS: [&str; 7] = ["dawn", "hearth", "deeps", "wilds", "ember", "gate", "starfall"];

pub fn boon_index(id: &str) -> Option<usize> {
    BOONS.iter().position(|b| *b == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_gen::{CHAPTERS, QUESTS};

    #[test]
    fn pack_ids_are_unique() {
        let mut ids: Vec<&str> = QUESTS.iter().map(|q| q.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "quest id duplicated");
    }

    #[test]
    fn every_chapter_has_one_star_and_a_main_line() {
        for ch in CHAPTERS {
            let qs: Vec<_> = QUESTS.iter().filter(|q| q.chapter == ch.id).collect();
            assert_eq!(qs.iter().filter(|q| q.chapter_star).count(), 1, "{}", ch.id);
            assert!(qs.iter().any(|q| q.tier == Tier::Main && !q.chapter_star), "{}", ch.id);
        }
    }

    #[test]
    fn chapter_stars_have_no_steps() {
        for q in QUESTS.iter().filter(|q| q.chapter_star) {
            assert!(q.steps.is_empty(), "{}", q.id);
        }
    }

    #[test]
    fn requires_refer_to_known_quests() {
        for q in QUESTS {
            for r in q.requires {
                assert!(QUESTS.iter().any(|x| x.id == *r), "{} requires {}", q.id, r);
            }
        }
    }

    #[test]
    fn boons_cover_pack_boons() {
        for ch in CHAPTERS {
            assert!(boon_index(ch.boon).is_some(), "{}", ch.boon);
        }
    }
}
