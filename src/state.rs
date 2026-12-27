//! 玩家进度状态 + 位集工具（纯逻辑，不依赖 mod_api，可 `cargo test`）。
//!
//! 落盘形状（`AttachmentType<PlayerState>`，见 docs §3.5）：
//! ```text
//! v     Int          schema 版本
//! ch    Int          已点亮章节位集（CHAPTERS 下标）
//! done  ByteArray    已完成任务位集（QUESTS 下标；最多 512 ⇒ 64 B）
//! boons Int          星辉位集（BOONS 下标）
//! dust  Int          星屑
//! trk   Int          追踪任务下标（-1 = 自动）
//! act   List<Compound>  活跃步骤：{ q: Int, s: Int, c: Int, t: Int, h: Int }
//! days  Int          存活天数
//! qn    Int          已完成任务计数（自定义统计 starguide:quests_done 的镜像）
//! flags Int          一次性标记位集（FLAG_CHART 等）
//! bty   ByteArray    委托槽：每槽 22 B（index u16 / counts 2×u32 / targets 2×u32 / left u32）
//! ```
//!
//! 编解码（`Compound`/`Tag`）等接上 SDK 的 mod_api 时在 lib.rs 里补；
//! 这一层只放「形状 + 纯逻辑 + 测试」，因为它是唯一会被状态机反复读写的数据。

pub const STATE_VERSION: u32 = 3;
/// 任务位集容量：新增任务只能往后追加，**永不复用下标**（删任务留空位）。
pub const MAX_QUESTS: usize = 512;
pub const WORDS: usize = MAX_QUESTS / 64;

/// 一次性标记：已经发过星图仪（一辈子只给一次）。
pub const FLAG_CHART: usize = 0;

/// 一个正在计数的步骤。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveStep {
    /// QUESTS 下标
    pub quest: u16,
    /// 步骤下标（任务内）
    pub step: u8,
    /// 计数（已封顶）
    pub count: u32,
    /// 开始时的服务端 tick，用来算「多久没进展」
    pub started: u32,
    /// 已给出的提示级别（0..=2）
    pub hinted: u8,
}

impl ActiveStep {
    pub const fn new(quest: u16, step: u8, now: u32) -> Self {
        Self { quest, step, count: 0, started: now, hinted: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub version: u32,
    pub chapters: u32,
    pub done: [u64; WORDS],
    pub boons: u32,
    pub dust: i32,
    pub track: i32,
    pub active: Vec<ActiveStep>,
    pub days: u32,
    pub quests_done: u32,
    /// 一次性标记位集（`FLAG_CHART` 等）。
    pub flags: u32,
    /// 委托槽（最多 `bounty::SLOTS` 个；空槽的 `index` = `bounty::EMPTY`）
    pub bounties: Vec<crate::bounty::Slot>,
    /// 星图志已收录的条目 id（60 生物 + 120 方块 + 40 群系 + 200 物品，最多 420 条）
    pub compendium: Vec<String>,
    /// 荒径的两个星标（槽 0 / 槽 1）
    pub marks: [Option<crate::boons::Mark>; 2],
    /// 荒径传送剩余冷却秒数（每秒服务端减 1）
    pub warp_left: u32,
    /// 余温加速剩余秒数
    pub hearth_left: u32,
    /// 星翼滑翔推进剩余秒数
    pub glide_left: u32,
    /// 星引归途上次使用的游戏日序号（-1 = 从未使用）
    pub recall_day: i32,
    /// 上次睡过的床（维度 + 坐标 + 朝向），星引归途的传送目标
    pub last_bed: Option<crate::boons::Mark>,
    /// 晨露上次触发的游戏日序号（-1 = 从未触发）
    pub dawn_day: i32,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            chapters: 0,
            done: [0; WORDS],
            boons: 0,
            dust: 0,
            track: -1,
            active: Vec::new(),
            days: 0,
            quests_done: 0,
            flags: 0,
            bounties: Vec::new(),
            compendium: Vec::new(),
            marks: [None, None],
            warp_left: 0,
            hearth_left: 0,
            glide_left: 0,
            recall_day: -1,
            last_bed: None,
            dawn_day: -1,
        }
    }
}

/// 位集：读。
pub fn bit_get(bits: &[u64], i: usize) -> bool {
    bits.get(i / 64).map(|w| (w >> (i % 64)) & 1 == 1).unwrap_or(false)
}

/// 位集：置位。
pub fn bit_set(bits: &mut [u64], i: usize) -> bool {
    let (w, b) = (i / 64, i % 64);
    if w >= bits.len() {
        return false;
    }
    let was = (bits[w] >> b) & 1 == 1;
    bits[w] |= 1u64 << b;
    !was
}

pub fn u32_get(bits: u32, i: usize) -> bool {
    i < 32 && (bits >> i) & 1 == 1
}

pub fn u32_set(bits: &mut u32, i: usize) -> bool {
    if i >= 32 {
        return false;
    }
    let was = (*bits >> i) & 1 == 1;
    *bits |= 1u32 << i;
    !was
}

impl PlayerState {
    pub fn is_done(&self, quest: usize) -> bool {
        bit_get(&self.done, quest)
    }

    /// 标记任务完成；返回是否**首次**完成（幂等）。
    pub fn mark_done(&mut self, quest: usize) -> bool {
        let fresh = bit_set(&mut self.done, quest);
        if fresh {
            self.quests_done = self.quests_done.saturating_add(1);
        }
        fresh
    }

    /// 标记完成但**不**计入 `quests_done`（跳过支线用：位集置上让后继解锁，统计不加）。
    pub fn mark_done_quiet(&mut self, quest: usize) -> bool {
        bit_set(&mut self.done, quest)
    }

    pub fn chapter_lit(&self, chapter: usize) -> bool {
        u32_get(self.chapters, chapter)
    }

    pub fn light_chapter(&mut self, chapter: usize) -> bool {
        u32_set(&mut self.chapters, chapter)
    }

    pub fn has_boon(&self, boon: usize) -> bool {
        u32_get(self.boons, boon)
    }

    pub fn grant_boon(&mut self, boon: usize) -> bool {
        u32_set(&mut self.boons, boon)
    }

    /// 一次性标记：读。
    pub fn flag(&self, i: usize) -> bool {
        u32_get(self.flags, i)
    }

    /// 一次性标记：置位；返回是否**首次**。
    pub fn set_flag(&mut self, i: usize) -> bool {
        u32_set(&mut self.flags, i)
    }

    /// 取（或建）某任务某步的活跃计数。
    pub fn step_mut(&mut self, quest: u16, step: u8, now: u32) -> &mut ActiveStep {
        if let Some(i) = self.active.iter().position(|a| a.quest == quest && a.step == step) {
            return &mut self.active[i];
        }
        self.active.push(ActiveStep::new(quest, step, now));
        self.active.last_mut().expect("just pushed")
    }

    /// 丢掉某任务的所有活跃步骤（完成/跳过后）。
    pub fn drop_active(&mut self, quest: u16) {
        self.active.retain(|a| a.quest != quest);
    }

    /// 活跃上限：1 主线 + 2 支线 + 1 委托 = 4。
    pub fn active_cap() -> usize {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitset_roundtrip() {
        let mut s = PlayerState::default();
        assert!(!s.is_done(0));
        assert!(s.mark_done(0));
        assert!(!s.mark_done(0), "second mark must be a no-op");
        assert!(s.is_done(0));
        assert!(!s.is_done(63));
        assert!(!s.is_done(64));
        assert!(s.mark_done(511));
        assert!(s.is_done(511));
        assert_eq!(s.quests_done, 2);
    }

    #[test]
    fn chapter_and_boon_bits() {
        let mut s = PlayerState::default();
        assert!(s.light_chapter(6));
        assert!(!s.light_chapter(6));
        assert!(s.chapter_lit(6));
        assert!(s.grant_boon(3));
        assert!(s.has_boon(3));
        assert!(!s.has_boon(31));
    }

    #[test]
    fn active_step_is_stable_and_capped() {
        let mut s = PlayerState::default();
        s.step_mut(12, 1, 100).count = 5;
        assert_eq!(s.step_mut(12, 1, 200).count, 5, "same step keeps its counter");
        assert_eq!(s.active.len(), 1);
        s.drop_active(12);
        assert!(s.active.is_empty());
        assert!(PlayerState::active_cap() <= 4);
    }

    #[test]
    fn quiet_mark_unlocks_without_counting() {
        let mut s = PlayerState::default();
        assert!(s.mark_done_quiet(5));
        assert!(s.is_done(5));
        assert_eq!(s.quests_done, 0, "skipping is not completing");
        assert!(!s.mark_done_quiet(5), "second time is a no-op");
    }

    #[test]
    fn one_shot_flags_stick() {
        let mut s = PlayerState::default();
        assert!(!s.flag(FLAG_CHART));
        assert!(s.set_flag(FLAG_CHART));
        assert!(!s.set_flag(FLAG_CHART), "second time is not first");
        assert!(s.flag(FLAG_CHART));
        assert!(!s.flag(31));
    }
}
