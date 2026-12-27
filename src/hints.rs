//! 提示节奏（纯逻辑，可 `cargo test`）。
//!
//! 设计（docs §2.7）：一步刚出现给「方向」（1 级）；60 秒没进展 → 「做法」（2 级）；
//! 120 秒没进展 → 「具体到配方」（3 级），同时解锁配方书；3 个游戏日没进展 → HUD 的 💡 常亮；
//! 7 天 → 自动拉到 3 级。
//!
//! 这里只算「现在该给到几级」和「要不要提醒」；文案在 lang 里：
//! `starguide.hint.<quest>.<step>.{0,1,2}`（1→.0，2→.1，3→.2）。

/// 20 tps ⇒ 1 分钟 = 1200 tick。
pub const MINUTE: u32 = 1200;
/// 1 个游戏日 = 24000 tick。
pub const DAY: u32 = 24_000;

/// 从「这一步开始 / 上次有进展」到现在过了 `elapsed` tick，该给到几级（1..=3）。
pub fn level(elapsed: u32) -> u8 {
    if elapsed >= MINUTE * 2 {
        3
    } else if elapsed >= MINUTE {
        2
    } else {
        1
    }
}

/// 卡关了（3 个游戏日没动）→ HUD 的 💡 常亮。
pub fn stuck(elapsed: u32) -> bool {
    elapsed >= DAY * 3
}

/// 7 天没动 → 不再等，直接拉到 3 级。
pub fn level_for(elapsed: u32) -> u8 {
    if elapsed >= DAY * 7 { 3 } else { level(elapsed) }
}

/// 这一步现在该给到几级（1..=3）；`shown` = 已经给过的级别（0 = 还没给过）。
/// `Some(level)` = 该升级了，说一次；`None` = 还没到下一级。
pub fn escalation(elapsed: u32, shown: u8) -> Option<u8> {
    let want = level_for(elapsed);
    if want > shown {
        Some(want)
    } else {
        None
    }
}

/// 级别变了才播提示音 / 刷新文本。
pub fn changed(old_level: u8, new_level: u8) -> bool {
    new_level > old_level
}

/// 这一级对应的 lang key（1→0，2→1，3→2）。
pub fn key(quest: &str, step: &str, level: u8) -> String {
    let idx = level.clamp(1, 3) - 1;
    format!("starguide.hint.{quest}.{step}.{idx}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_step_up_with_time() {
        assert_eq!(level(0), 1);
        assert_eq!(level(MINUTE - 1), 1);
        assert_eq!(level(MINUTE), 2);
        assert_eq!(level(MINUTE * 2 - 1), 2);
        assert_eq!(level(MINUTE * 2), 3);
        assert_eq!(level(u32::MAX), 3);
    }

    #[test]
    fn stuck_after_three_days() {
        assert!(!stuck(DAY * 3 - 1));
        assert!(stuck(DAY * 3));
        assert_eq!(level_for(DAY * 7), 3);
        assert_eq!(level_for(0), 1);
    }

    #[test]
    fn only_report_changes_upwards() {
        assert!(changed(1, 2));
        assert!(!changed(2, 2));
        assert!(!changed(3, 2));
    }

    #[test]
    fn key_mapping_clamps() {
        assert_eq!(key("dawn_first_tree", "logs", 1), "starguide.hint.dawn_first_tree.logs.0");
        assert_eq!(key("dawn_first_tree", "logs", 2), "starguide.hint.dawn_first_tree.logs.1");
        assert_eq!(key("dawn_first_tree", "logs", 3), "starguide.hint.dawn_first_tree.logs.2");
        assert_eq!(key("q", "s", 9), "starguide.hint.q.s.2");
        assert_eq!(key("q", "s", 0), "starguide.hint.q.s.0");
    }

    #[test]
    fn escalation_only_moves_up() {
        assert_eq!(escalation(0, 0), Some(1));
        assert_eq!(escalation(0, 1), None, "level 1 is the HUD text itself");
        assert_eq!(escalation(MINUTE, 1), Some(2));
        assert_eq!(escalation(MINUTE, 2), None);
        assert_eq!(escalation(MINUTE * 2, 2), Some(3));
        assert_eq!(escalation(DAY * 7, 3), None, "maxed out");
    }
}
