//! 把步骤目标（`Obj`）变成「图标 + 中文目标物名 + 维度/位置提示」（纯逻辑，可 `cargo test`）。

use crate::quest::{Obj, Target};

/// 目标展示信息。
pub struct TargetInfo {
    /// 画在详情卡左侧的物品图标 id
    pub icon: &'static str,
    /// 简短中文名（目标物或地点）
    pub label: String,
    /// 动作动词（挖 / 放 / 做 / 烧 / 拿 / 杀 / 吃 / 去…）
    pub verb: &'static str,
}

fn name_for_id(id: &str) -> &'static str {
    match id {
        "minecraft:oak_log" => "橡木原木",
        "minecraft:crafting_table" => "工作台",
        "minecraft:cobblestone" => "圆石",
        "minecraft:stone" => "石头",
        "minecraft:stone_pickaxe" => "石镐",
        "minecraft:wooden_pickaxe" => "木镐",
        "minecraft:furnace" => "熔炉",
        "minecraft:iron_ingot" => "铁锭",
        "minecraft:iron_pickaxe" => "铁镐",
        "minecraft:iron_helmet" => "铁头盔",
        "minecraft:iron_chestplate" => "铁胸甲",
        "minecraft:iron_leggings" => "铁护腿",
        "minecraft:iron_boots" => "铁靴子",
        "minecraft:bread" => "面包",
        "minecraft:bed" => "床",
        "minecraft:torch" => "火把",
        "minecraft:diamond" => "钻石",
        "minecraft:diamond_ore" => "钻石矿",
        "minecraft:deepslate" => "深板岩",
        "minecraft:redstone_ore" => "红石矿",
        "minecraft:redstone" => "红石",
        "minecraft:lapis_lazuli" => "青金石",
        "minecraft:enchanting_table" => "附魔台",
        "minecraft:obsidian" => "黑曜石",
        "minecraft:flint_and_steel" => "打火石",
        "minecraft:netherrack" => "下界岩",
        "minecraft:quartz" => "下界石英",
        "minecraft:blaze_rod" => "烈焰棒",
        "minecraft:soul_sand" => "灵魂沙",
        "minecraft:ender_pearl" => "末影珍珠",
        "minecraft:eye_of_ender" => "末影之眼",
        "minecraft:brewing_stand" => "酿造台",
        "minecraft:chorus_fruit" => "紫颂果",
        "minecraft:beacon" => "信标",
        "minecraft:netherite_ingot" => "下界合金锭",
        "minecraft:trial_key" => "试炼钥匙",
        "minecraft:map" => "地图",
        "minecraft:cartography_table" => "制图台",
        "minecraft:compass" => "指南针",
        "minecraft:wheat" => "小麦",
        "minecraft:apple" => "苹果",
        _ => "",
    }
}

fn tag_info(t: &str) -> (&'static str, &'static str, &'static str) {
    match t {
        "minecraft:logs" => ("minecraft:oak_log", "任意原木", "砍"),
        "minecraft:base_stone_overworld" => ("minecraft:stone", "石头/深板岩", "挖"),
        "minecraft:stone_crafting_materials" => ("minecraft:cobblestone", "圆石类材料", "挖"),
        "starguide:bounty_hostiles" => ("minecraft:rotten_flesh", "敌对生物", "击杀"),
        "starguide:food" => ("minecraft:bread", "食物", "吃"),
        "starguide:iron_armor" => ("minecraft:iron_chestplate", "铁护甲", "做"),
        "starguide:netherite_armor" => ("minecraft:netherite_chestplate", "下界合金护甲", "做"),
        "starguide:wilds_biomes" => ("minecraft:grass_block", "野外群系", "到访"),
        _ => ("minecraft:paper", "", ""),
    }
}

fn target_icon_id(t: Target, verb: &str) -> String {
    match t {
        Target::Id(id) => {
            if !verb.is_empty() && id == "minecraft:wheat" {
                return "minecraft:wheat".to_string();
            }
            id.to_string()
        }
        Target::Tag(tag) => {
            let (icon, _, _) = tag_info(tag);
            icon.to_string()
        }
    }
}

fn target_label(t: Target, tag_fallback: &str) -> String {
    match t {
        Target::Id(id) => {
            if let Some(z) = crate::compendium_gen::label_zh(id) {
                return z.to_string();
            }
            let zh = name_for_id(id);
            if !zh.is_empty() {
                zh.to_string()
            } else {
                let short = id.rsplit(':').next().unwrap_or(id);
                short.replace('_', " ")
            }
        }
        Target::Tag(tag) => {
            let (_, name, _) = tag_info(tag);
            if !name.is_empty() {
                name.to_string()
            } else {
                let short = tag.rsplit(':').next().unwrap_or(tag).replace('_', " ");
                if tag_fallback.is_empty() { short } else { format!("{short}（{tag_fallback}）") }
            }
        }
    }
}

/// 把一个目标 `Obj` 转成界面友好的 `(图标 id, 中文目标物名, 动词)`。
pub fn info(o: &Obj) -> (String, String, &'static str) {
    // 返回 (icon_id, label, verb)
    match *o {
        Obj::Pick { block, .. } => {
            let verb = match block {
                Target::Tag(t) => tag_info(t).2,
                Target::Id(_) => "挖",
            };
            (target_icon_id(block, verb), target_label(block, ""), verb)
        }
        Obj::Place { block, .. } => (target_icon_id(block, "放"), target_label(block, ""), "放"),
        Obj::Craft { item, .. } => (target_icon_id(item, "做"), target_label(item, ""), "合成"),
        Obj::Smelt { item, .. } => (target_icon_id(item, "烧"), target_label(item, ""), "熔炼"),
        Obj::Have { item, .. } => (target_icon_id(item, "拿"), target_label(item, ""), "持有"),
        Obj::Obtain { item, .. } => (target_icon_id(item, "拿"), target_label(item, ""), "获得"),
        Obj::Kill { entity, .. } => {
            let label = match entity {
                Target::Id("minecraft:blaze") => "烈焰人".to_string(),
                Target::Id("minecraft:ender_dragon") => "末影龙".to_string(),
                Target::Id("minecraft:warden") => "监守者".to_string(),
                Target::Id("minecraft:enderman") => "末影人".to_string(),
                Target::Tag("starguide:bounty_hostiles") => "敌对生物".to_string(),
                _ => target_label(entity, ""),
            };
            let icon = match label.as_str() {
                "烈焰人" => "minecraft:blaze_powder",
                "末影人" => "minecraft:ender_pearl",
                _ => "minecraft:iron_sword",
            };
            (icon.to_string(), label, "击杀")
        }
        Obj::Eat { item, .. } => (target_icon_id(item, "吃"), target_label(item, ""), "吃"),
        Obj::VisitBiome { biome, .. } => {
            let label = match biome {
                Target::Tag("starguide:wilds_biomes") => "荒野群系".to_string(),
                Target::Id("minecraft:pale_garden") => "苍白花园".to_string(),
                _ => target_label(biome, ""),
            };
            ("minecraft:grass_block".to_string(), label, "到访")
        }
        Obj::EnterDimension(dim) => {
            let (label, icon) = match dim {
                "minecraft:the_nether" => ("下界", "minecraft:netherrack"),
                "minecraft:the_end" => ("末地", "minecraft:end_stone"),
                _ => ("指定维度", "minecraft:ender_pearl"),
            };
            (icon.to_string(), label.to_string(), "前往")
        }
        Obj::ReachY { y, below } => {
            let label = if below { format!("深度 Y ≤ {y}") } else { format!("高度 Y ≥ {y}") };
            ("minecraft:compass".to_string(), label, "到达")
        }
        Obj::DistanceFromSpawn { min } => ("minecraft:map".to_string(), format!("距出生点 {min} 格"), "远行"),
        Obj::Advancement(id) => {
            let label = match id {
                s if s.contains("blaze") => "烈焰人相关进度",
                s if s.contains("stronghold") || s.contains("eye_spy") => "找到要塞",
                s if s.contains("bastion") || s.contains("loot_bastion") => "堡垒遗迹",
                _ => "特定成就进度",
            };
            ("minecraft:writable_book".to_string(), label.to_string(), "达成")
        }
        Obj::Trade { .. } => ("minecraft:emerald".to_string(), "村民交易".to_string(), "进行"),
        Obj::Fish { .. } => ("minecraft:fishing_rod".to_string(), "钓鱼".to_string(), "完成"),
        Obj::Sleep { .. } => ("minecraft:red_bed".to_string(), "在床上睡到天亮".to_string(), "完成"),
        Obj::Tame { .. } => ("minecraft:bone".to_string(), "驯服动物".to_string(), "完成"),
        Obj::Enchant { .. } => ("minecraft:enchanting_table".to_string(), "附魔".to_string(), "完成"),
        Obj::Brew { .. } => ("minecraft:brewing_stand".to_string(), "酿造药水".to_string(), "完成"),
        Obj::DaysSurvived { .. } => ("minecraft:clock".to_string(), "存活天数".to_string(), "累计"),
        Obj::ChapterLit(ch) => {
            let label = match ch {
                "dawn" => "点亮「启明」",
                "hearth" => "点亮「炉火」",
                "deeps" => "点亮「深脉」",
                "wilds" => "点亮「荒径」",
                "ember" => "点亮「星烬」",
                "gate" => "点亮「终焉之门」",
                _ => "点亮星宿",
            };
            ("starguide:chart".to_string(), label.to_string(), "")
        }
        Obj::Stat { .. } => ("minecraft:paper".to_string(), "统计目标".to_string(), "累计"),
        Obj::XpLevel { .. } => ("minecraft:experience_bottle".to_string(), "经验等级".to_string(), "达到"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_gen::{BOUNTIES, QUESTS};

    #[test]
    fn every_quest_step_and_bounty_has_nonempty_label_and_namespaced_icon() {
        for q in QUESTS {
            for s in q.steps {
                let (icon, label, _verb) = info(&s.objective);
                assert!(!label.trim().is_empty(), "empty label for {}", s.id);
                assert!(icon.contains(':'), "icon {icon} not namespaced");
                assert!(!icon.ends_with("wheat_seeds_placeholder"));
            }
        }
        for b in BOUNTIES {
            for o in b.objectives {
                let (icon, label, _) = info(&o.objective);
                assert!(!label.trim().is_empty(), "bounty {} empty label", b.id);
                assert!(icon.contains(':'));
            }
        }
    }

    #[test]
    fn known_objectives_read_naturally() {
        let logs = Obj::Pick { block: Target::Tag("minecraft:logs"), count: 8 };
        let (icon, label, verb) = info(&logs);
        assert_eq!(icon, "minecraft:oak_log");
        assert_eq!(label, "任意原木");
        assert_eq!(verb, "砍");
    }
}
