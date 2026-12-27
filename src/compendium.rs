//! 星图志（图鉴）收集与里程碑（纯逻辑，不依赖 mod_api，可 `cargo test`）。
//!
//! 四类图鉴（生物 60 / 方块 120 / 群系 40 / 物品 200），数据来自 `compendium_gen.rs`。
//! 只把属于精选清单的条目记入存档，因此条目数有上界（合计最多 420 条）。
//! 里程碑 30% / 60% / 100% 自动发放星屑，每档只发一次（用 `PlayerState.flags` 的位记录）。

use crate::compendium_gen;
use crate::state::PlayerState;

/// 里程碑奖励在 `flags` 里的起始位（`FLAG_CHART` 占 0 位，1..=12 给图鉴）。
pub const FLAG_COMP_BASE: usize = 1;

pub fn kind_index(kind: &str) -> usize {
    compendium_gen::KINDS.iter().position(|k| *k == kind).unwrap_or(usize::MAX)
}

/// 某类已收集数量。
pub fn count(st: &PlayerState, kind: &str) -> usize {
    let entries = compendium_gen::entries(kind);
    if entries.is_empty() {
        return 0;
    }
    st.compendium
        .iter()
        .filter(|id| entries.contains(&id.as_str()))
        .count()
}

pub fn total(kind: &str) -> usize {
    compendium_gen::entries(kind).len()
}

/// 完成百分比（0..=100，整数向下取整）。
pub fn pct(st: &PlayerState, kind: &str) -> u32 {
    let t = total(kind);
    if t == 0 {
        return 0;
    }
    ((count(st, kind) * 100) / t) as u32
}

pub fn is_seen(st: &PlayerState, id: &str) -> bool {
    st.compendium.iter().any(|x| x == id)
}

/// 记录一条发现；返回是否**新收录**（不在精选清单内或已收录则返回 false）。
pub fn record(st: &mut PlayerState, id: &str) -> bool {
    if st.compendium.len() >= 512 {
        return false;
    }
    let in_pack = compendium_gen::KINDS.iter().any(|k| compendium_gen::entries(k).contains(&id));
    if !in_pack || is_seen(st, id) {
        return false;
    }
    st.compendium.push(id.to_string());
    true
}

/// 第 `mi`（0..3）档里程碑是否已达成（按整数比例精确判定，不靠四舍五入）。
pub fn milestone_reached(st: &PlayerState, kind: &str, mi: usize) -> bool {
    let Some(&mp) = compendium_gen::MILESTONES.get(mi) else { return false };
    let t = total(kind);
    if t == 0 {
        return false;
    }
    count(st, kind) * 100 >= t * mp as usize
}

/// 该档里程碑奖励是否已发放。
pub fn milestone_claimed(st: &PlayerState, kind: &str, mi: usize) -> bool {
    st.flag(FLAG_COMP_BASE + kind_index(kind) * 3 + mi)
}

/// 扫描全部四类，发放新达成的里程碑星屑。
/// 返回 `(kind_idx, milestone_idx, dust)` 列表，供表现层播提示/音效。
pub fn collect_milestones(st: &mut PlayerState) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    for (ki, kind) in compendium_gen::KINDS.iter().enumerate() {
        for mi in 0..compendium_gen::MILESTONES.len() {
            if milestone_claimed(st, kind, mi) || !milestone_reached(st, kind, mi) {
                continue;
            }
            st.set_flag(FLAG_COMP_BASE + ki * 3 + mi);
            let dust = compendium_gen::MILESTONE_DUST[mi];
            st.dust = st.dust.saturating_add(dust);
            out.push((ki, mi, dust));
        }
    }
    out
}

/// 条目 → 该条目所属的类别名（用于图鉴详情展示）。
pub fn category_of(id: &str) -> Option<&'static str> {
    for k in compendium_gen::KINDS {
        if compendium_gen::entries(k).contains(&id) {
            return Some(k);
        }
    }
    None
}

/// 编码为字节（每条：`kind u8 + len u16 LE + utf8`）。不落任何外部标签绑定。
pub fn to_bytes(ids: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for id in ids {
        let kb = match category_of(id) {
            Some("mobs") => 0u8,
            Some("blocks") => 1,
            Some("biomes") => 2,
            Some("items") => 3,
            _ => continue,
        };
        let b = id.as_bytes();
        if b.len() > u16::MAX as usize {
            continue;
        }
        out.push(kb);
        out.extend_from_slice(&(b.len() as u16).to_le_bytes());
        out.extend_from_slice(b);
    }
    out
}

/// 解码字节（容错：截断/脏字节直接截断返回已解析部分，绝不 panic）。
pub fn from_bytes(raw: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 <= raw.len() {
        let kb = raw[i];
        let n = u16::from_le_bytes([raw[i + 1], raw[i + 2]]) as usize;
        i += 3;
        if kb > 3 || i + n > raw.len() {
            break;
        }
        if let Ok(s) = std::str::from_utf8(&raw[i..i + n]) {
            out.push(s.to_string());
        }
        i += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compendium_gen::MOBS;

    #[test]
    fn record_dedups_and_ignores_unknown_ids() {
        let mut st = PlayerState::default();
        assert!(record(&mut st, "minecraft:zombie"));
        assert!(!record(&mut st, "minecraft:zombie"), "duplicate not counted twice");
        assert!(!record(&mut st, "minecraft:not_a_compendium_mob"));
        assert_eq!(count(&st, "mobs"), 1);
        assert_eq!(count(&st, "blocks"), 0);
    }

    #[test]
    fn milestones_fire_once_at_exact_thresholds() {
        let mut st = PlayerState::default();
        // 生物 60 只：18 只是 30%
        for m in MOBS.iter().take(17) {
            record(&mut st, m);
        }
        assert!(collect_milestones(&mut st).is_empty(), "17/60 = 28% < 30%");
        record(&mut st, MOBS[17]);
        let got = collect_milestones(&mut st);
        assert_eq!(got, vec![(0, 0, 20)]);
        assert_eq!(st.dust, 20);
        assert!(collect_milestones(&mut st).is_empty(), "never paid twice");
        assert!(milestone_claimed(&st, "mobs", 0));
        assert!(!milestone_claimed(&st, "mobs", 1));
    }

    #[test]
    fn bytes_roundtrip_and_garbage_tolerated() {
        let ids = vec!["minecraft:zombie".to_string(), "minecraft:stone".to_string(), "minecraft:plains".to_string()];
        let raw = to_bytes(&ids);
        assert_eq!(from_bytes(&raw), ids);

        let mut dirty = raw.clone();
        dirty.extend_from_slice(&[1, 200]);
        assert_eq!(from_bytes(&dirty), ids, "trailing partial entry ignored");
        assert_eq!(from_bytes(&[9, 9, 9, 99]), Vec::<String>::new());
    }
}
