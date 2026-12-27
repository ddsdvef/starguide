//! 附件 ↔ 纯数据 blob（不依赖 mod_api，可 `cargo test`）。
//!
//! SDK 侧只做机械映射（`lib.rs` 的 `STATE` 编解码）：
//! ```text
//! Compound {                      <- horizon 的附件 compound
//!   "v":     Int                 <- blob.v
//!   "ch":    Int                 <- blob.ch
//!   "done":  ByteArray           <- blob.done      （WORDS × 8 字节，小端）
//!   "boons": Int
//!   "dust":  Int
//!   "trk":   Int
//!   "days":  Int
//!   "qn":    Int
//!   "fl":    Int                 <- blob.flags
//!   "act":   ByteArray           <- blob.act       （每步 12 字节，见 act_to_bytes）
//! }
//! ```
//! 把 `act` 也压成字节数组而不是 `List<Compound>`：只用 `Int` + `ByteArray` 两种 Tag，
//! 编解码代码量最小、跨版本最稳，且 4 步 × 12 B = 48 B。

use crate::bounty::{Slot, EMPTY, MAX_OBJ};
use crate::state::{ActiveStep, PlayerState, STATE_VERSION, WORDS};

/// 一步的二进制长度：q(2) + s(1) + h(1) + c(4) + t(4)。
pub const ACT_STRIDE: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateBlob {
    pub v: i32,
    pub ch: i32,
    pub done: Vec<u8>,
    pub boons: i32,
    pub dust: i32,
    pub trk: i32,
    pub days: i32,
    pub qn: i32,
    pub flags: i32,
    pub act: Vec<u8>,
    pub bty: Vec<u8>,
    pub cmp: Vec<u8>,
    pub mrk: Vec<u8>,
    pub wcd: i32,
    pub hth: i32,
    pub gld: i32,
    pub rday: i32,
    pub bed: Vec<u8>,
    pub dday: i32,
}

/// 活跃步骤 → 12 字节/步（小端）。
pub fn act_to_bytes(act: &[ActiveStep]) -> Vec<u8> {
    let mut out = Vec::with_capacity(act.len() * ACT_STRIDE);
    for a in act {
        out.extend_from_slice(&a.quest.to_le_bytes());
        out.push(a.step);
        out.push(a.hinted);
        out.extend_from_slice(&a.count.to_le_bytes());
        out.extend_from_slice(&a.started.to_le_bytes());
    }
    out
}

/// 12 字节/步 → 活跃步骤；尾部不足 12 字节的残余直接丢弃（以后再加字段时不至于炸旧存档）。
pub fn act_from_bytes(bytes: &[u8]) -> Vec<ActiveStep> {
    bytes
        .chunks_exact(ACT_STRIDE)
        .map(|c| ActiveStep {
            quest: u16::from_le_bytes([c[0], c[1]]),
            step: c[2],
            hinted: c[3],
            count: u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            started: u32::from_le_bytes([c[8], c[9], c[10], c[11]]),
        })
        .collect()
}

/// 一个委托槽的二进制长度：index(2) + counts(8) + targets(8) + left(4)。
pub const BOUNTY_STRIDE: usize = 2 + MAX_OBJ * 4 + MAX_OBJ * 4 + 4;

/// 委托槽 → 字节（小端）。
pub fn bounties_to_bytes(slots: &[Slot]) -> Vec<u8> {
    let mut out = Vec::with_capacity(slots.len() * BOUNTY_STRIDE);
    for s in slots {
        out.extend_from_slice(&s.index.to_le_bytes());
        for c in s.counts {
            out.extend_from_slice(&c.to_le_bytes());
        }
        for t in s.targets {
            out.extend_from_slice(&t.to_le_bytes());
        }
        out.extend_from_slice(&s.left.to_le_bytes());
    }
    out
}

/// 字节 → 委托槽；尾部不足一槽的残余直接丢弃（以后再加字段时不至于炸旧存档）。
pub fn bounties_from_bytes(bytes: &[u8]) -> Vec<Slot> {
    bytes
        .chunks_exact(BOUNTY_STRIDE)
        .map(|c| {
            let index = u16::from_le_bytes([c[0], c[1]]);
            let mut counts = [0u32; MAX_OBJ];
            let mut targets = [0u32; MAX_OBJ];
            for i in 0..MAX_OBJ {
                let o = 2 + i * 4;
                counts[i] = u32::from_le_bytes([c[o], c[o + 1], c[o + 2], c[o + 3]]);
            }
            for i in 0..MAX_OBJ {
                let o = 2 + MAX_OBJ * 4 + i * 4;
                targets[i] = u32::from_le_bytes([c[o], c[o + 1], c[o + 2], c[o + 3]]);
            }
            let o = 2 + MAX_OBJ * 8;
            let left = u32::from_le_bytes([c[o], c[o + 1], c[o + 2], c[o + 3]]);
            // 坏数据：index 越界的当空槽（宁可少一个委托，不要崩）
            if index == EMPTY || (index as usize) >= crate::pack_gen::BOUNTIES.len() {
                Slot::default()
            } else {
                Slot { index, counts, targets, left }
            }
        })
        .collect()
}

pub fn to_blob(s: &PlayerState) -> StateBlob {
    let mut done = Vec::with_capacity(WORDS * 8);
    for w in s.done {
        done.extend_from_slice(&w.to_le_bytes());
    }
    StateBlob {
        v: s.version as i32,
        ch: s.chapters as i32,
        done,
        boons: s.boons as i32,
        dust: s.dust,
        trk: s.track,
        days: s.days as i32,
        qn: s.quests_done as i32,
        flags: s.flags as i32,
        act: act_to_bytes(&s.active),
        bty: bounties_to_bytes(&s.bounties),
        cmp: crate::compendium::to_bytes(&s.compendium),
        mrk: crate::boons::marks_to_bytes(&s.marks),
        wcd: s.warp_left.min(i32::MAX as u32) as i32,
        hth: s.hearth_left.min(i32::MAX as u32) as i32,
        gld: s.glide_left.min(i32::MAX as u32) as i32,
        rday: s.recall_day,
        bed: s.last_bed.as_ref().map(|m| m.to_bytes()).unwrap_or_default(),
        dday: s.dawn_day,
    }
}

/// 解码 + 版本迁移。任何缺字段/短字节都按默认值兜底，绝不让存档直接打不开。
pub fn from_blob(b: &StateBlob) -> PlayerState {
    let mut done = [0u64; WORDS];
    for (i, w) in done.iter_mut().enumerate() {
        let off = i * 8;
        if b.done.len() >= off + 8 {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&b.done[off..off + 8]);
            *w = u64::from_le_bytes(raw);
        }
    }
    let s = PlayerState {
        version: b.v.max(0) as u32,
        chapters: b.ch.max(0) as u32,
        done,
        boons: b.boons.max(0) as u32,
        dust: b.dust,
        track: b.trk,
        active: act_from_bytes(&b.act),
        days: b.days.max(0) as u32,
        quests_done: b.qn.max(0) as u32,
        flags: b.flags.max(0) as u32,
        bounties: bounties_from_bytes(&b.bty),
        compendium: crate::compendium::from_bytes(&b.cmp),
        marks: crate::boons::marks_from_bytes(&b.mrk),
        warp_left: b.wcd.max(0) as u32,
        hearth_left: b.hth.max(0) as u32,
        glide_left: b.gld.max(0) as u32,
        recall_day: b.rday,
        last_bed: crate::boons::Mark::from_bytes(&b.bed),
        dawn_day: b.dday,
    };
    migrate(s)
}

/// 存档版本迁移（示例：0 → 1 只是把版本号抬上来；以后每次加字段都在这里加一支）。
fn migrate(mut s: PlayerState) -> PlayerState {
    while s.version < STATE_VERSION {
        match s.version {
            0 | 1 => {
                // v0/v1 没有图鉴、星标、冷却等字段（缺字段解码时已给默认值），抬到最新版
                s.version = crate::state::STATE_VERSION;
            }
            _ => {
                s.version = STATE_VERSION;
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::bit_get;

    fn sample() -> PlayerState {
        let mut s = PlayerState::default();
        s.mark_done(0);
        s.mark_done(7);
        s.mark_done(511);
        s.light_chapter(0);
        s.light_chapter(3);
        s.grant_boon(0);
        s.dust = 128;
        s.track = 12;
        s.days = 42;
        s.flags = 1;
        s.active.push(ActiveStep { quest: 3, step: 1, count: 7, started: 1000, hinted: 2 });
        s.active.push(ActiveStep { quest: 9, step: 0, count: 0, started: 2000, hinted: 0 });
        s.compendium.push("minecraft:zombie".to_string());
        s.marks[0] = Some(crate::boons::Mark { dim: "minecraft:overworld".into(), x: 12, y: 65, z: -34, yaw: 45.0 });
        s.warp_left = 45;
        s.hearth_left = 20;
        s.glide_left = 2;
        s.recall_day = 12;
        s.last_bed = Some(crate::boons::Mark { dim: "minecraft:overworld".into(), x: 1, y: 70, z: 2, yaw: 0.0 });
        s
    }

    #[test]
    fn blob_roundtrip() {
        let s = sample();
        let b = to_blob(&s);
        let back = from_blob(&b);
        assert_eq!(back, s);
        assert!(bit_get(&back.done, 511));
    }

    #[test]
    fn blob_is_small() {
        let b = to_blob(&sample());
        assert_eq!(b.done.len(), WORDS * 8, "64 B bitset");
        assert_eq!(b.act.len(), 2 * ACT_STRIDE);
    }

    #[test]
    fn short_or_dirty_bytes_are_tolerated() {
        let mut b = to_blob(&sample());
        b.done.truncate(10); // 只有 1 个 word + 2 字节
        b.act.extend_from_slice(&[9, 9, 9]); // 尾部残余
        b.v = 0; // 旧版本
        let back = from_blob(&b);
        assert_eq!(back.version, STATE_VERSION, "migrated");
        assert!(bit_get(&back.done, 0), "first word survived");
        assert!(!bit_get(&back.done, 100), "missing words are zero");
        assert_eq!(back.active.len(), 2, "trailing garbage ignored");
    }

    #[test]
    fn negative_values_are_clamped() {
        let mut b = StateBlob::default();
        b.v = -3;
        b.ch = -1;
        b.boons = -5;
        b.days = -7;
        b.qn = -1;
        b.flags = -1;
        let s = from_blob(&b);
        assert_eq!(s.chapters, 0);
        assert_eq!(s.boons, 0);
        assert_eq!(s.days, 0);
        assert_eq!(s.quests_done, 0);
        assert_eq!(s.flags, 0);
        assert_eq!(s.version, STATE_VERSION);
    }

    #[test]
    fn bounty_slots_roundtrip() {
        let mut slots: Vec<Slot> = Vec::new();
        crate::bounty::take(&mut slots, 0, 7).expect("slot 0");
        crate::bounty::take(&mut slots, 2, 9).expect("slot 1");
        let back = bounties_from_bytes(&bounties_to_bytes(&slots));
        assert_eq!(back.len(), 2);
        assert_eq!(back, slots);
        assert_eq!(bounties_to_bytes(&slots).len(), 2 * BOUNTY_STRIDE);
    }

    #[test]
    fn dirty_bounty_bytes_are_tolerated() {
        // 尾部残余
        let mut raw = vec![0u8; BOUNTY_STRIDE + 3];
        raw[0..2].copy_from_slice(&0u16.to_le_bytes()); // bounty_logs
        raw[2 + 16..2 + 20].copy_from_slice(&100u32.to_le_bytes()); // left
        let slots = bounties_from_bytes(&raw);
        assert_eq!(slots.len(), 1, "trailing bytes ignored");
        assert_eq!(slots[0].index, 0);
        assert_eq!(slots[0].left, 100);

        // index 越界 → 当空槽
        let mut bad = vec![0u8; BOUNTY_STRIDE];
        bad[0..2].copy_from_slice(&9999u16.to_le_bytes());
        let slots = bounties_from_bytes(&bad);
        assert!(slots[0].is_empty(), "unknown bounty becomes an empty slot");
    }

    #[test]
    fn act_bytes_roundtrip() {
        let act = sample().active;
        let back = act_from_bytes(&act_to_bytes(&act));
        assert_eq!(back, act);
    }
}
