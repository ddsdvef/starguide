//! 奖励计划（纯逻辑，可 `cargo test`）。
//!
//! 任务完成 → 一组 `Action`：
//! - 一部分改状态（`Currency` → 星屑，`Boon` → 星辉位集）；
//! - 一部分变成原版命令（`Xp` / `GiveItem` / `Effect` / `UnlockRecipes`），
//!   表现层统一走命令，和资源包 / 多人 / 原版客户端都一致。

use crate::pack_gen::QuestDef;
use crate::quest::{Reward, Target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Xp(u32),
    GiveItem { item: String, count: u32 },
    Currency(u32),
    Effect { effect: String, seconds: u32, amplifier: u32 },
    Boon(String),
    UnlockRecipes(Vec<String>),
}

/// 把一个任务的奖励展开成动作列表（顺序 = 数据里的顺序 + 末尾的解锁配方）。
pub fn plan(q: &QuestDef) -> Vec<Action> {
    let mut out = Vec::new();
    for r in q.rewards {
        match r {
            Reward::Xp(n) => out.push(Action::Xp(*n)),
            Reward::Currency(n) => out.push(Action::Currency(*n)),
            Reward::Item { item, count } => {
                // 只有具体 id 能 /give；#tag 的物品奖励在数据校验阶段就该被避免
                if let Target::Id(id) = item {
                    out.push(Action::GiveItem { item: (*id).to_string(), count: *count });
                }
            }
            Reward::Effect { effect, seconds, amplifier } => out.push(Action::Effect {
                effect: (*effect).to_string(),
                seconds: *seconds,
                amplifier: *amplifier,
            }),
            Reward::Boon(b) => out.push(Action::Boon((*b).to_string())),
        }
    }
    if !q.unlock_recipes.is_empty() {
        out.push(Action::UnlockRecipes(q.unlock_recipes.iter().map(|s| s.to_string()).collect()));
    }
    out
}

/// 所有 `Currency` 动作之和（加到 `PlayerState::dust`）。
pub fn currency_of(actions: &[Action]) -> i32 {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Currency(n) => Some(*n as i32),
            _ => None,
        })
        .sum()
}

/// 所有 `Boon` 动作的 id。
pub fn boons_of(actions: &[Action]) -> Vec<&str> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Boon(b) => Some(b.as_str()),
            _ => None,
        })
        .collect()
}

/// 变成原版命令（选择器固定 `@s`——命令以该玩家身份执行）。
pub fn commands(actions: &[Action]) -> Vec<String> {
    let mut out = Vec::new();
    for a in actions {
        match a {
            Action::Xp(n) => out.push(format!("/xp add @s {n}")),
            Action::GiveItem { item, count } => out.push(format!("/give @s {item} {count}")),
            Action::Effect { effect, seconds, amplifier } => {
                out.push(format!("/effect give @s {effect} {seconds} {amplifier}"))
            }
            Action::UnlockRecipes(rs) => {
                for r in rs {
                    out.push(format!("/recipe give @s {r}"));
                }
            }
            Action::Currency(_) | Action::Boon(_) => {} // 改状态，不发命令
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::quest_index;
    use crate::pack_gen::QUESTS;

    fn q(id: &str) -> &'static QuestDef {
        &QUESTS[quest_index(id).expect("quest") as usize]
    }

    #[test]
    fn first_quest_plan_is_exact() {
        let p = plan(q("dawn_first_tree"));
        assert_eq!(
            p,
            vec![
                Action::Xp(20),
                Action::Currency(2),
                Action::UnlockRecipes(vec!["minecraft:wooden_pickaxe".to_string()]),
            ]
        );
        assert_eq!(currency_of(&p), 2);
        assert_eq!(commands(&p), vec!["/xp add @s 20", "/recipe give @s minecraft:wooden_pickaxe"]);
    }

    #[test]
    fn chapter_star_grants_boon_and_currency() {
        let p = plan(q("dawn_lit"));
        assert_eq!(boons_of(&p), vec!["dawn"]);
        assert_eq!(currency_of(&p), 5);
        // boon / currency 不发命令
        assert!(commands(&p).is_empty());
    }

    #[test]
    fn effect_reward_becomes_effect_command() {
        let p = plan(q("dawn_first_night"));
        let cmds = commands(&p);
        assert!(cmds.iter().any(|c| c.contains("/effect give @s minecraft:regeneration 30 0")), "{cmds:?}");
        assert_eq!(currency_of(&p), 3);
    }

    #[test]
    fn every_quest_plan_is_non_empty() {
        for (i, qd) in QUESTS.iter().enumerate() {
            let p = plan(qd);
            assert!(!p.is_empty(), "quest #{i} {} has no reward action", qd.id);
        }
    }
}
