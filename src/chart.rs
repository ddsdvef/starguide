//! 星图屏的视图模型（纯逻辑，可 `cargo test`）。
//!
//! 屏幕那一层只做两件事：按这里的行摆按钮、把 `Text::translate` 的 key 交给客户端翻译。
//! 「这条任务现在什么状态、第几步、几步做完」全在这里算，方便单测兜住。

use crate::engine;
use crate::pack_gen::{CHAPTERS, QUESTS};
use crate::state::PlayerState;

/// 一条任务在星图上的状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// 还没解锁（前置没齐，或同章支线槽已满）
    Locked,
    /// 正在跑；本章星核也算（它就是这一章的目标）
    Active,
    /// 已完成
    Done,
}

/// 星图上一个节点的全部信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuestRow {
    pub qi: u16,
    pub state: RowState,
    /// 已完成的必需步 / 必需步总数（星核 = 前置完成数 / 前置总数）
    pub done_steps: u32,
    pub total_steps: u32,
    /// 当前必需步的 (下标, 已计数, 需要)；星核 / 已完成 = None
    pub objective: Option<(u8, u32, u32)>,
}

/// 详情抽屉里的一行步骤。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepRow {
    pub idx: u8,
    pub optional: bool,
    pub done: bool,
    pub cur: u32,
    pub need: u32,
}

/// 章节 id → 下标。
pub fn chapter_of_id(id: &str) -> Option<usize> {
    CHAPTERS.iter().position(|c| c.id == id)
}

/// 章节是否已开放（第 0 章永远开放；之后要求上一章点亮）。
pub fn chapter_open(st: &PlayerState, chapter: usize) -> bool {
    chapter == 0 || st.chapter_lit(chapter - 1)
}

/// 某章的任务，按星座节点顺序（`star` 升序）。下标 = 节点号。
pub fn chapter_quests(chapter: usize) -> Vec<u16> {
    let mut v: Vec<(u8, u16)> = QUESTS
        .iter()
        .enumerate()
        .filter(|(_, q)| chapter_of_id(q.chapter) == Some(chapter))
        .map(|(i, q)| (q.star, i as u16))
        .collect();
    v.sort_unstable();
    v.into_iter().map(|(_, i)| i).collect()
}

/// 某条任务的状态。
pub fn row_state(st: &PlayerState, qi: u16) -> RowState {
    let Some(q) = QUESTS.get(qi as usize) else { return RowState::Locked };
    if st.is_done(qi as usize) {
        return RowState::Done;
    }
    if engine::is_active(st, qi) {
        return RowState::Active;
    }
    // 星核没有步骤、不会「活跃」：章节开了它就是这一章的目标
    if q.chapter_star {
        return match chapter_of_id(q.chapter) {
            Some(ci) if chapter_open(st, ci) => RowState::Active,
            _ => RowState::Locked,
        };
    }
    RowState::Locked
}

/// 一章的视图（一行一个节点）。
pub fn chapter_view(st: &PlayerState, chapter: usize) -> Vec<QuestRow> {
    chapter_quests(chapter)
        .into_iter()
        .map(|qi| {
            let q = &QUESTS[qi as usize];
            let state = row_state(st, qi);
            let (done_steps, total_steps) = crate::focus::step_progress(q, st, qi);
            let objective = if state == RowState::Active {
                crate::focus::current(q, st, qi)
            } else {
                None
            };
            QuestRow { qi, state, done_steps, total_steps, objective }
        })
        .collect()
}

/// 选中任务的步骤行（可选步也列出来，但不挡进度）。
pub fn steps_of(st: &PlayerState, qi: u16) -> Vec<StepRow> {
    let Some(q) = QUESTS.get(qi as usize) else { return Vec::new() };
    q.steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let need = s.objective.count();
            let cur = engine::count_of(st, qi, i as u8).min(need);
            StepRow {
                idx: i as u8,
                optional: s.optional,
                done: engine::complete(&s.objective, cur),
                cur,
                need,
            }
        })
        .collect()
}

fn fnv(mut h: u64, v: u64) -> u64 {
    h ^= v;
    h.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 进度指纹：星图屏靠它判断「控件要不要重建」（换了章节 / 换了选中也会重建）。
pub fn state_tag(st: &PlayerState) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in st.done {
        h = fnv(h, w);
    }
    h = fnv(h, st.chapters as u64);
    h = fnv(h, st.track as u64);
    h = fnv(h, st.active.len() as u64);
    for a in &st.active {
        h = fnv(h, ((a.quest as u64) << 32) | ((a.step as u64) << 24) | a.count as u64);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::quest_index;
    use crate::state::bit_set;

    #[test]
    fn chapter_quests_are_ordered_by_star() {
        let mut total = 0;
        for ci in 0..CHAPTERS.len() {
            let qs = chapter_quests(ci);
            total += qs.len();
            assert!(!qs.is_empty(), "chapter {ci} has no quests");
            let stars: Vec<u8> = qs.iter().map(|i| QUESTS[*i as usize].star).collect();
            let mut sorted = stars.clone();
            sorted.sort_unstable();
            assert_eq!(stars, sorted, "chapter {ci} nodes follow star order");
            assert!(qs.len() <= CHAPTERS[ci].nodes.len(), "chapter {ci} has more quests than nodes");
            for qi in qs {
                assert_eq!(chapter_of_id(QUESTS[qi as usize].chapter), Some(ci));
            }
        }
        assert_eq!(total, QUESTS.len(), "every quest belongs to exactly one chapter");
    }

    #[test]
    fn row_state_goes_locked_active_done() {
        let mut st = PlayerState::default();
        engine::settle(&mut st, 0);
        let first = quest_index("dawn_first_tree").unwrap();
        let later = quest_index("dawn_stone_tools").unwrap();
        assert_eq!(row_state(&st, first), RowState::Active);
        assert_eq!(row_state(&st, later), RowState::Locked);

        // 把它标成完成 → Done
        st.mark_done(first as usize);
        assert_eq!(row_state(&st, first), RowState::Done);
    }

    #[test]
    fn chapter_star_shows_as_the_goal_until_lit() {
        let mut st = PlayerState::default();
        engine::settle(&mut st, 0);
        let star = quest_index("dawn_lit").unwrap();
        assert_eq!(row_state(&st, star), RowState::Active, "the star is chapter 1's goal");
        st.mark_done(star as usize);
        assert_eq!(row_state(&st, star), RowState::Done);
    }

    #[test]
    fn chapter_view_carries_objective_counts() {
        let mut st = PlayerState::default();
        engine::settle(&mut st, 0);
        let q1 = quest_index("dawn_first_tree").unwrap();
        // 砍 3 根原木（目标 8）
        let mut step = st.step_mut(q1, 0, 1);
        step.count = 3;
        let view = chapter_view(&st, 0);
        let row = view.iter().find(|r| r.qi == q1).expect("row");
        assert_eq!(row.state, RowState::Active);
        assert_eq!(row.objective, Some((0, 3, 8)));
        assert_eq!((row.done_steps, row.total_steps), (0, 2));
    }

    #[test]
    fn steps_of_reports_each_step() {
        let mut st = PlayerState::default();
        engine::settle(&mut st, 0);
        let q1 = quest_index("dawn_first_tree").unwrap();
        let steps = steps_of(&st, q1);
        assert_eq!(steps.len(), 2);
        assert!(steps.iter().all(|s| !s.done && s.cur == 0));
        assert_eq!(steps[0].need, 8);
        assert_eq!(steps[1].need, 1);
        // 打满第一步
        st.step_mut(q1, 0, 2).count = 8;
        let steps = steps_of(&st, q1);
        assert!(steps[0].done);
        assert_eq!(steps[0].cur, 8);
        assert!(!steps[1].done);
    }

    #[test]
    fn state_tag_moves_with_progress_and_track() {
        let mut st = PlayerState::default();
        let a = state_tag(&st);
        assert_eq!(a, state_tag(&st), "stable");

        let mut b = st.clone();
        b.quests_done = 1; // 只是计数，不改位集
        let _ = b;
        let mut c = st.clone();
        bit_set(&mut c.done, 0);
        assert_ne!(a, state_tag(&c), "done bits change the tag");

        let mut d = st.clone();
        d.active.push(crate::state::ActiveStep { quest: 1, step: 0, count: 5, started: 0, hinted: 0 });
        assert_ne!(a, state_tag(&d), "counters change the tag");

        let mut e = st.clone();
        e.track = 3;
        assert_ne!(a, state_tag(&e), "tracking changes the tag");

        st.mark_done(0);
        assert_eq!(state_tag(&st), state_tag(&c), "same bitset ⇒ same tag");
    }
}
