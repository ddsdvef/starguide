//! 委托（bounty）：限时、可重复、按权重抽的任务（纯逻辑，可 `cargo test`）。
//!
//! - 同时最多 `SLOTS` = 3 个；每个委托 1–2 个目标；
//! - 目标计数在 `count_min..=count_max` 里压（`Obj` 里存的是下限，上限在 `count_max`）；
//! - 完成后星屑在 `dust_min..=dust_max` 里压，经验固定；
//! - 计时存「还剩多少 tick」而不是绝对时间：跟着 1 Hz 心跳减，重开服务器 / 换存档都不会漂。

use crate::engine::{self, Trig};
use crate::pack_gen::{BountyDef, BOUNTIES};
use crate::state::PlayerState;

/// 同时最多几个委托。
pub const SLOTS: usize = 3;
/// 每个委托最多几个目标（数据里都是 1 个，留余量）。
pub const MAX_OBJ: usize = 2;
/// 空槽的 `index`。
pub const EMPTY: u16 = u16::MAX;
/// 20 tick = 1 秒；1 分钟 = 1200 tick。
pub const MINUTE: u32 = 1200;

/// 一个委托槽。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// `BOUNTIES` 下标；`EMPTY` = 空槽
    pub index: u16,
    /// 每个目标已经做了多少
    pub counts: [u32; MAX_OBJ],
    /// 每个目标要做多少（接的时候压出来的）
    pub targets: [u32; MAX_OBJ],
    /// 还剩多少 tick
    pub left: u32,
}

impl Default for Slot {
    fn default() -> Self {
        Self { index: EMPTY, counts: [0; MAX_OBJ], targets: [0; MAX_OBJ], left: 0 }
    }
}

impl Slot {
    pub fn is_empty(&self) -> bool {
        self.index == EMPTY
    }

    /// 还剩多少分钟（向上取整，给玩家看的）。
    pub fn minutes_left(&self) -> u32 {
        self.left.div_ceil(MINUTE)
    }

    /// 第 0 个目标的 (已做, 要做)——数据里每个委托只有一个目标。
    pub fn first(&self) -> (u32, u32) {
        (self.counts[0], self.targets[0])
    }
}

/// 压一个区间：同一个 `seed` 一定得到同一个数（纯函数，好测）。
pub fn lerp(lo: u32, hi: u32, seed: u64) -> u32 {
    if hi <= lo {
        return lo;
    }
    let span = (hi - lo) as u64 + 1;
    lo + (seed % span) as u32
}

/// 章节够不够：点亮过的章节数 ≥ `requires_chapter`。
pub fn unlocked(st: &PlayerState, b: &BountyDef) -> bool {
    st.chapters.count_ones() as u8 >= b.requires_chapter
}

/// 按权重抽一个候选：已解锁、且没接过的。返回 `BOUNTIES` 下标。
pub fn roll(st: &PlayerState, slots: &[Slot], seed: u64) -> Option<u16> {
    let mut pool: Vec<(u16, u32)> = Vec::new();
    for (i, b) in BOUNTIES.iter().enumerate() {
        let qi = i as u16;
        if !unlocked(st, b) {
            continue;
        }
        if slots.iter().any(|s| s.index == qi) {
            continue;
        }
        pool.push((qi, b.weight.max(1) as u32));
    }
    if pool.is_empty() {
        return None;
    }
    let total: u32 = pool.iter().map(|(_, w)| *w).sum();
    let mut pick = (seed % total as u64) as u32;
    for (qi, w) in pool {
        if pick < w {
            return Some(qi);
        }
        pick -= w;
    }
    None
}

/// 接一个委托：放进空槽（没空槽就失败）。目标与时限在这里压。
pub fn take(slots: &mut Vec<Slot>, index: u16, seed: u64) -> Option<usize> {
    let b = BOUNTIES.get(index as usize)?;
    let pos = if let Some(i) = slots.iter().position(|s| s.is_empty()) {
        i
    } else if slots.len() < SLOTS {
        slots.push(Slot::default());
        slots.len() - 1
    } else {
        return None;
    };

    let mut s = Slot {
        index,
        counts: [0; MAX_OBJ],
        targets: [0; MAX_OBJ],
        left: b.minutes as u32 * MINUTE,
    };
    for (i, o) in b.objectives.iter().enumerate().take(MAX_OBJ) {
        let lo = o.objective.count();
        let hi = o.count_max.max(lo);
        s.targets[i] = lerp(lo, hi, seed.wrapping_add(i as u64 * 7919));
    }
    slots[pos] = s;
    Some(pos)
}

/// 槽里这个委托是否所有目标都达标了。
fn ready(b: &BountyDef, s: &Slot) -> bool {
    if b.objectives.is_empty() {
        return false;
    }
    b.objectives
        .iter()
        .enumerate()
        .take(MAX_OBJ)
        .all(|(i, _)| s.targets[i] == 0 || s.counts[i] >= s.targets[i])
}

/// 把一次触发喂给所有槽。
///
/// 返回**刚刚全部达标**的委托下标，并把它们的槽清空（调用方去发奖励、说一声）。
pub fn advance(slots: &mut Vec<Slot>, trig: &Trig<'_>, in_tag: &dyn Fn(&str, &str) -> bool) -> Vec<u16> {
    let mut done: Vec<u16> = Vec::new();
    for s in slots.iter_mut() {
        if s.is_empty() {
            continue;
        }
        let Some(b) = BOUNTIES.get(s.index as usize) else {
            *s = Slot::default();
            continue;
        };
        for (i, o) in b.objectives.iter().enumerate().take(MAX_OBJ) {
            let target = s.targets[i];
            if target == 0 || s.counts[i] >= target {
                continue;
            }
            if let Some(new) = engine::advance_to(&o.objective, s.counts[i], target, trig, in_tag) {
                s.counts[i] = new;
            }
        }
        if ready(b, s) {
            done.push(s.index);
            *s = Slot::default();
        }
    }
    done
}

/// 心跳：每个槽的剩余时间减 `ticks`；返回过期的委托下标，并把槽清空。
pub fn expire(slots: &mut Vec<Slot>, ticks: u32) -> Vec<u16> {
    let mut gone: Vec<u16> = Vec::new();
    for s in slots.iter_mut() {
        if s.is_empty() {
            continue;
        }
        s.left = s.left.saturating_sub(ticks);
        if s.left == 0 {
            gone.push(s.index);
            *s = Slot::default();
        }
    }
    gone
}

/// 完成一个委托的奖励：(星屑, 经验)。`seed` 决定星屑落在区间哪一点上。
pub fn reward(b: &BountyDef, seed: u64) -> (u32, u32) {
    (lerp(b.dust_min, b.dust_max, seed), b.xp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag_in(tag: &str, id: &str) -> bool {
        match tag {
            "minecraft:logs" => id.ends_with("_log"),
            "starguide:bounty_hostiles" => id == "minecraft:zombie",
            _ => false,
        }
    }

    /// 点亮 n 章。
    fn with_chapters(n: usize) -> PlayerState {
        let mut st = PlayerState::default();
        for c in 0..n {
            st.light_chapter(c);
        }
        st
    }

    #[test]
    fn lerp_stays_in_range_and_is_deterministic() {
        for seed in 0..50u64 {
            let v = lerp(6, 10, seed);
            assert!((6..=10).contains(&v), "{v}");
            assert_eq!(v, lerp(6, 10, seed));
        }
        assert_eq!(lerp(7, 7, 12345), 7, "empty range");
        assert_eq!(lerp(9, 3, 0), 9, "inverted range keeps lo");
        // 区间里每个数都能取到
        let mut seen: Vec<u32> = (0..50).map(|s| lerp(6, 10, s)).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, vec![6, 7, 8, 9, 10]);
    }

    #[test]
    fn roll_needs_a_lit_chapter_and_never_dupes() {
        let mut st = PlayerState::default();
        assert_eq!(roll(&st, &[], 0), None, "no chapters lit ⇒ nothing unlocked");

        st.light_chapter(0);
        // 只有 requires_chapter <= 1 的能接（bounty_logs）
        for seed in 0..20 {
            assert_eq!(roll(&st, &[], seed), Some(0), "seed {seed}");
        }
        // 已经接了就抽不到
        let taken = Slot { index: 0, ..Slot::default() };
        assert_eq!(roll(&st, std::slice::from_ref(&taken), 0), None);

        // 点亮 2 章后池子变大：抽出来的都必须已解锁
        let st2 = with_chapters(2);
        let mut got = Vec::new();
        for seed in 0..64 {
            if let Some(qi) = roll(&st2, &[], seed) {
                assert!(unlocked(&st2, &BOUNTIES[qi as usize]));
                got.push(qi);
            }
        }
        got.sort_unstable();
        got.dedup();
        assert!(got.len() >= 2, "different seeds should reach different bounties: {got:?}");
    }

    #[test]
    fn take_rolls_targets_and_time() {
        let mut slots: Vec<Slot> = Vec::new();
        let pos = take(&mut slots, 0, 7).expect("slot");
        assert_eq!(pos, 0);
        let s = slots[0];
        assert_eq!(s.index, 0);
        let (lo, hi) = (24, 48);
        assert!((lo..=hi).contains(&s.targets[0]), "target {} out of {lo}..{hi}", s.targets[0]);
        assert_eq!(s.left, 20 * MINUTE, "20 minutes");
        assert_eq!(s.minutes_left(), 20);
        // 同一个 seed 结果一样
        let mut other: Vec<Slot> = Vec::new();
        take(&mut other, 0, 7);
        assert_eq!(other[0], s);
    }

    #[test]
    fn slots_are_capped_at_three() {
        let mut slots: Vec<Slot> = Vec::new();
        for i in 0..3 {
            assert!(take(&mut slots, i as u16, i as u64).is_some(), "slot {i}");
        }
        assert!(take(&mut slots, 3, 3).is_none(), "fourth bounty is refused");
        // 放弃一个就能再接
        slots[1] = Slot::default();
        assert!(take(&mut slots, 3, 3).is_some());
    }

    #[test]
    fn advance_needs_the_rolled_target() {
        let mut st = with_chapters(1);
        st.chapters = 0b1;
        let mut slots: Vec<Slot> = Vec::new();
        take(&mut slots, 0, 7).expect("slot");
        let target = slots[0].targets[0];
        assert!(target >= 24);

        // 差一点：不完成，但计数往前走
        let done = advance(&mut slots, &Trig::Pick { block: "minecraft:oak_log", n: target - 1 }, &tag_in);
        assert!(done.is_empty());
        assert_eq!(slots[0].counts[0], target - 1);

        // 最后一根 → 完成，槽被清空
        let done = advance(&mut slots, &Trig::Pick { block: "minecraft:birch_log", n: 1 }, &tag_in);
        assert_eq!(done, vec![0]);
        assert!(slots[0].is_empty());

        // 再喂一次不会又完成
        assert!(advance(&mut slots, &Trig::Pick { block: "minecraft:oak_log", n: 1 }, &tag_in).is_empty());
    }

    #[test]
    fn a_trigger_only_moves_matching_objectives() {
        let mut slots: Vec<Slot> = Vec::new();
        take(&mut slots, 2, 1).expect("bounty_hunt");
        assert_eq!(slots[0].index, 2);
        // 砍木头不该涨「杀敌对」
        advance(&mut slots, &Trig::Pick { block: "minecraft:oak_log", n: 10 }, &tag_in);
        assert_eq!(slots[0].counts[0], 0);
        advance(&mut slots, &Trig::Kill { entity: "minecraft:zombie", n: 3 }, &tag_in);
        assert_eq!(slots[0].counts[0], 3);
    }

    #[test]
    fn expire_takes_the_slot_away_at_zero() {
        let mut slots: Vec<Slot> = Vec::new();
        take(&mut slots, 0, 0).expect("slot");
        let left = slots[0].left;
        assert!(expire(&mut slots, left - 1).is_empty());
        assert_eq!(slots[0].left, 1);
        assert_eq!(expire(&mut slots, 1), vec![0], "expired at zero");
        assert!(slots[0].is_empty());
    }

    #[test]
    fn reward_is_inside_the_data_range() {
        for (i, b) in BOUNTIES.iter().enumerate() {
            for seed in [0u64, 1, 7, 99, 12345] {
                let (dust, xp) = reward(b, seed);
                assert!(
                    (b.dust_min..=b.dust_max).contains(&dust),
                    "{}: dust {dust} out of {}..{}",
                    b.id, b.dust_min, b.dust_max
                );
                assert_eq!(xp, b.xp, "{}: xp is fixed", b.id);
                let _ = i;
            }
            assert!(b.dust_max >= b.dust_min, "{}: dust range", b.id);
            assert!(!b.objectives.is_empty(), "{}: no objectives", b.id);
            assert!(b.minutes > 0, "{}: no time limit", b.id);
        }
    }
}
