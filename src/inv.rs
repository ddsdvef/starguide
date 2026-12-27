//! 背包差分（纯逻辑，可 `cargo test`）。
//!
//! 槽号用原版 `Inventory` 的编号（文档 `PlayerRef::inventory_slots`）：0–35 主背包（0–8 快捷栏）、36–39 脚到头、40 副手、41 body、42 saddle。
//! 我们把它压成两类触发：
//! - `have`：每种物品**当前总数**（「持有 X」目标用它）
//! - `gained`：相对上一次快照的**正增量**（「累计获得 X」目标用它）
//!
//! 注意（反刷）：这里只算正增量，还没扣「玩家自己丢出去又捡回来」的那部分。
//! 设计文档 §3.6 的完整做法要接 `player_destroy_item` / `item_toss` 两个钩子扣减；
//! 在那之前，`obtain` 类目标（末影珍珠、紫颂果、试炼钥匙）标记为 TODO。

use std::collections::BTreeMap;

/// 一格的快照；空格用 `item: ""`、`count: 0`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub item: String,
    pub count: u32,
}

impl Slot {
    pub fn new(item: &str, count: u32) -> Self {
        Self { item: item.to_string(), count }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// 每种物品的当前总数（按 id 排序）
    pub have: Vec<(String, u32)>,
    /// 每种物品的正增量（按 id 排序）
    pub gained: Vec<(String, u32)>,
}

fn totals(slots: &[Slot]) -> BTreeMap<&str, u32> {
    let mut m: BTreeMap<&str, u32> = BTreeMap::new();
    for s in slots {
        if s.count == 0 || s.item.is_empty() {
            continue;
        }
        *m.entry(s.item.as_str()).or_insert(0) += s.count;
    }
    m
}

/// 计算差分。
///
/// - `prev = None`：**第一次**看到该玩家（还没有快照）⇒ 把「全部现存」当 `have`，`gained` 记 0。
/// - `prev = Some(上一帧)`：正常差分；上一帧是**空背包**（东西都丢光了）时要如实报 `gained`
///   —— 所以「没有快照」和「快照是空的」必须用 `Option` 区分开。
pub fn diff(prev: Option<&[Slot]>, cur: &[Slot]) -> Diff {
    let now = totals(cur);
    let mut have = Vec::with_capacity(now.len());
    let mut gained = Vec::new();
    match prev {
        None => {
            for (item, n) in &now {
                have.push(((*item).to_string(), *n));
            }
        }
        Some(prev) => {
            let before = totals(prev);
            for (item, n) in &now {
                have.push(((*item).to_string(), *n));
                let was = before.get(item).copied().unwrap_or(0);
                if *n > was {
                    gained.push(((*item).to_string(), *n - was));
                }
            }
        }
    }
    Diff { have, gained }
}

/// 某物品在快照里的总数。
pub fn count_of(slots: &[Slot], item: &str) -> u32 {
    totals(slots).get(item).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pairs: &[(&str, u32)]) -> Vec<Slot> {
        pairs.iter().map(|(i, c)| Slot::new(i, *c)).collect()
    }

    #[test]
    fn have_aggregates_across_slots() {
        let cur = snap(&[
            ("minecraft:oak_log", 10),
            ("minecraft:oak_log", 6),
            ("", 0),
            ("minecraft:stone", 3),
        ]);
        let d = diff(None, &cur);
        assert_eq!(
            d.have,
            vec![("minecraft:oak_log".to_string(), 16), ("minecraft:stone".to_string(), 3)]
        );
        assert_eq!(count_of(&cur, "minecraft:oak_log"), 16);
    }

    #[test]
    fn first_snapshot_does_not_report_gains() {
        let cur = snap(&[("minecraft:diamond", 5)]);
        let d = diff(None, &cur);
        assert!(d.gained.is_empty(), "logging in with items is not 'obtaining' them");
        assert_eq!(d.have, vec![("minecraft:diamond".to_string(), 5)]);
    }

    #[test]
    fn gains_are_positive_deltas() {
        let prev = snap(&[("minecraft:oak_log", 4), ("minecraft:dirt", 10)]);
        let cur = snap(&[("minecraft:oak_log", 12), ("minecraft:dirt", 2), ("minecraft:stick", 1)]);
        let d = diff(Some(&prev), &cur);
        assert_eq!(
            d.gained,
            vec![("minecraft:oak_log".to_string(), 8), ("minecraft:stick".to_string(), 1)]
        );
        assert!(d.gained.iter().all(|(i, _)| i != "minecraft:dirt"), "losing items is not a gain");
    }

    #[test]
    fn dropping_then_picking_up_counts_once_per_snapshot() {
        // 第一帧：有 8 根；第二帧：丢光了；第三帧：又捡回来
        let a = snap(&[("minecraft:oak_log", 8)]);
        let b: Vec<Slot> = vec![];
        let c = snap(&[("minecraft:oak_log", 8)]);
        let d1 = diff(Some(&a), &b);
        assert!(d1.gained.is_empty());
        let d2 = diff(Some(&b), &c);
        // 目前会算成「又获得 8 根」——反刷扣减等 player_destroy_item 钩子接上（见文件头 TODO）
        assert_eq!(d2.gained, vec![("minecraft:oak_log".to_string(), 8)]);
    }

    #[test]
    fn diff_is_sorted_and_empty_slots_ignored() {
        let cur = snap(&[("", 0), ("minecraft:bread", 3), ("", 5)]);
        let d = diff(None, &cur);
        assert_eq!(d.have, vec![("minecraft:bread".to_string(), 3)]);
        assert_eq!(count_of(&cur, "minecraft:bread"), 3);
        assert_eq!(count_of(&cur, "minecraft:apple"), 0);
    }
}
